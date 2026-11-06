//! The window (D1, D2): file tree, note editor and outline, in GPUI with `zorite-editor` as the
//! editing surface. Compiled only with the `window` feature, so tests and every other crate stay
//! headless. All decisions it draws are made by the headless models of this crate: `FileTreeState`
//! (REQ-FOLD-2), the outline (REQ-TOC-1), the catalog (REQ-SET-3) and the icons (REQ-VIS-4).
//!
//! Written against the GPUI snapshot `gpui-pre =0.3.9` and `zorite-editor 0.11` from their published
//! API notes, not compiled. Expect small API mismatches on the first build.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::AnyView;
use gpui::RenderImage;
use gpui::{
    App, Bounds, ClickEvent, Context, Div, Entity, FocusHandle, IntoElement, KeyBinding, KeyDownEvent, ParentElement,
    AnyElement, MouseMoveEvent, PathBuilder, Render, Role, ScrollHandle, SharedString,
    Styled, Window, WindowBounds, WindowOptions, actions, canvas, div, point, prelude::*, px, rgb, size,
};
use std::sync::atomic::{AtomicUsize, Ordering};

use regolith_markdown_app_model::{Catalog, Registry, Surface, Theme, ThemeKind, builtin_themes, format_message, lookup, new_registry};
use regolith_markdown_blocks::DEFAULT_BLOCK_TIMEOUT;
use regolith_markdown_editor_ui::{EditorPalette, syntax_style};
use regolith_markdown_syntax::scan;
use regolith_markdown_vault_core::{
    Fingerprint, FileKind, Resolution, SaveOutcome, Vault, VaultOptions, VaultPath, open_vault,
};
use zorite_editor::{EditorEvent, EditorState};

use crate::applog::{AppLog, default_log_dir, describe_key, install_panic_hook, user_settings_path};
use crate::foldstore;
use crate::pdfview::{PAGE_GAP, PdfFailure, PdfView, dark_invert};
use regolith_markdown_pdf_core::{FitMode, HayroBackend, PageImage};
use regolith_markdown_vcs::Vcs;
use regolith_markdown_workspace::CalloutFold;
use crate::blockviews::{BlockViews, CardAction, CardState, toggle_task_bytes, visible_rows};
use crate::tabs::{TabId, TabList};
use crate::graphview::{self, LinkTo, NoteEntry};
use crate::graphnav::{self, ClickAction, Viewport};
use regolith_markdown_index::{Index, IndexOptions, open_index};
use regolith_markdown_workspace::FsSource;
use crate::shell::{list_view, radius};
use regolith_markdown_graph::{CancelToken, Direction, GraphData, LARGE_GRAPH_NODES, Layout, LargeGraphNotice, LayoutOptions, NodeKind, Point, Positions, new_layout, positions_from_text, positions_to_text};
use crate::graphfilter;
use gpui::{Image, ImageFormat, MouseButton, MouseDownEvent, MouseUpEvent, ObjectFit, ScrollWheelEvent, img};
use regolith_markdown_blocks::TocEntry;
use regolith_markdown_blocks::query::{Clock, RowTarget};
use regolith_markdown_tasks::{IndexedTask, Weekday};
use crate::catalog::english_catalog;
use crate::filetree::{FileTreeState, RowKind, TreeAction};
use crate::icons::icon;
use crate::outline::{build_outline, outline_rows, toggle_collapsed};

actions!(regolith, [SaveNote, ShowLocalGraph, CycleEditorMode, CalloutCollapsed, CalloutOpen, NewTab, CloseTab, ReopenClosedTab]);

/// How long the keyboard must rest before an edited note is written (D60). Autosave is on by default; a
/// setting for it comes with the settings screen.
const AUTOSAVE_MS: u64 = 2000;

/// What the window needs to start.
pub struct LaunchOptions {
    /// Where this run's log goes; `None` means [`default_log_dir`].
    pub log_dir: Option<PathBuf>,
    /// The folder that is the vault.
    pub vault_root: PathBuf,
    /// Use the dark theme.
    pub dark: bool,
}

#[derive(Clone, Copy)]
struct Palette {
    background: u32,
    surface: u32,
    text: u32,
    muted: u32,
    accent: u32,
    border: u32,
    link: u32,
    error: u32,
}

fn token(theme: &Theme, name: &str) -> u32 {
    theme
        .colors
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, c)| (u32::from(c.r) << 16) | (u32::from(c.g) << 8) | u32::from(c.b))
        .unwrap_or(0x80_80_80)
}

fn palette_of(theme: &Theme) -> Palette {
    Palette {
        background: token(theme, "background"),
        surface: token(theme, "surface"),
        text: token(theme, "text"),
        muted: token(theme, "text-muted"),
        accent: token(theme, "accent"),
        border: token(theme, "border"),
        link: token(theme, "link"),
        error: token(theme, "error"),
    }
}

/// A block's card in the note (6.18.12 WP 8, REQ-BLK-13, REQ-BLK-8): its text alternative, its
/// removal badge and a refreshing mark while a newer drawing is on its way.
struct BlockCard {
    /// The card's stable id: its element id and its key in the accessibility tree (REQ-QRY-14).
    id: SharedString,
    state: CardState,
    /// The "refreshing" mark, from the message catalog (REQ-SET-4).
    refreshing_label: String,
    /// The queue of clicks, performed by the window (REQ-QRY-10, REQ-TASK-6, REQ-TOC-1).
    actions: Rc<RefCell<Vec<CardAction>>>,
}

/// The accessibility role of a card (REQ-BLK-13, REQ-QRY-14), from the role word `BlockOutput::role`
/// gives: a query list is a list, a query table is a table, a count is a status, a failed block is an
/// alert, and a picture is an image with its text alternative as its label.
fn accessible_role(role: &str) -> Role {
    match role {
        "list" => Role::List,
        "table" => Role::Table,
        "status" => Role::Status,
        "alert" => Role::Alert,
        "document" => Role::Document,
        _ => Role::Image,
    }
}

impl Render for BlockCard {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let is_table = self.state.role == "table";
        let is_list = self.state.role == "list";
        // Every element that carries a role needs a stable id (gpui's StatefulInteractiveElement). The
        // card's label is its text alternative, which already says the counts ("Table with 4 rows and
        // 4 columns"), so a screen reader announces them before the rows.
        let mut card = div()
            .id(self.id.clone())
            .role(accessible_role(self.state.role))
            .aria_label(self.state.alt.clone())
            .flex()
            .flex_col()
            .gap_1()
            .p_2();
        // A picture is drawn as an image (SVG, 6.18.9); the text alternative stays for screen readers.
        match &self.state.picture {
            Some(svg) => {
                let picture = img(Arc::new(Image::from_bytes(ImageFormat::Svg, svg.clone().into_bytes())))
                    .w_full()
                    .h(px(self.state.height))
                    .object_fit(ObjectFit::Contain);
                card = card.child(picture);
            }
            None => card = card.child(self.state.alt.clone()),
        }
        if let Some(badge) = &self.state.badge {
            card = card.child(badge.clone());
        }
        if self.state.refreshing {
            card = card.child(self.refreshing_label.clone());
        }
        // Element ids only need to be unique among siblings of this card; a running number does that.
        let mut serial = 0usize;
        if is_table && !self.state.columns.is_empty() {
            serial += 1;
            let mut header = div()
                .id((self.id.clone(), serial))
                .role(Role::Row)
                .flex()
                .flex_row()
                .gap_2();
            for name in &self.state.columns {
                serial += 1;
                header = header.child(
                    div()
                        .id((self.id.clone(), serial))
                        .role(Role::ColumnHeader)
                        .child(name.clone()),
                );
            }
            card = card.child(header);
        } else if !self.state.columns.is_empty() {
            card = card.child(self.state.columns.join("  ·  "));
        }
        for row in self.state.rows.iter().take(visible_rows(self.state.height)) {
            serial += 1;
            let mut line = div()
                .id((self.id.clone(), serial))
                .role(if is_table {
                    Role::Row
                } else if is_list {
                    Role::ListItem
                } else {
                    Role::Group
                })
                .flex()
                .flex_row()
                .gap_2();
            if let Some(action) = &row.toggle {
                let queue = Rc::clone(&self.actions);
                let action = action.clone();
                let mark = if row.done { "☑" } else { "☐" };
                line = line.child(
                    div()
                        .child(mark)
                        .on_mouse_down(MouseButton::Left, move |_, _, _| queue.borrow_mut().push(action.clone())),
                );
            }
            let mut text = if is_table && row.cells.len() > 1 {
                // A table row: one cell per column, each a cell of the row for assistive technology.
                let mut cells = div().flex().flex_row().gap_2();
                for cell in &row.cells {
                    serial += 1;
                    cells = cells.child(
                        div()
                            .id((self.id.clone(), serial))
                            .role(Role::Cell)
                            .child(cell.clone()),
                    );
                }
                cells
            } else {
                div().child(row.cells.join("  ·  "))
            };
            if let Some(action) = &row.open {
                let queue = Rc::clone(&self.actions);
                let action = action.clone();
                text = text.on_mouse_down(MouseButton::Left, move |_, _, _| queue.borrow_mut().push(action.clone()));
            }
            card = card.child(line.child(text));
        }
        card
    }
}

struct OpenNote {
    path: VaultPath,
    fingerprint: Fingerprint,
}

/// One tab: its note, its editor (with its own undo history and caret), whether its text has unsaved changes, and
/// its scroll position (REQ-WIN-2, BV-2).
struct NoteTab {
    open: Option<OpenNote>,
    editor: Entity<EditorState>,
    dirty: bool,
    scroll: ScrollHandle,
}

/// The steps a graph is laid out with when it opens (REQ-GRPH-3).
const GRAPH_STEPS: u32 = 300;
/// How often an open graph brings the index up to date with the folder (REQ-GRPH-4). `[A]`.
const GRAPH_CHECK_EVERY: Duration = Duration::from_secs(5);
/// The map's size in pixels, and the margin kept around the nodes.
const MAP_WIDTH: f32 = 960.0;
const MAP_HEIGHT: f32 = 640.0;
const MAP_MARGIN: f32 = 40.0;

/// The window's command registry with the local-graph command registered (REQ-GRPH-2, REQ-CMD-1). The handler
/// counts dispatches; the window reads the count right after dispatching, so the work stays on the UI thread.
fn graph_registry() -> (Box<dyn Registry>, Arc<AtomicUsize>) {
    let requests = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&requests);
    let mut registry = new_registry();
    // The registry refuses a duplicate id; this command is registered once, so the result is ignored.
    let _ = registry.register(
        graphview::local_graph_command_spec(),
        Box::new(move |_surface| {
            counter.fetch_add(1, Ordering::SeqCst);
        }),
    );
    (registry, requests)
}

/// What a pointer drag over the graph map is doing (REQ-GRPH-6). `last` is the pointer's last window position.
/// `moved` says whether it has moved, which tells a drag from a click.
#[derive(Clone, Debug, PartialEq)]
enum GraphDrag {
    Pan { last: (f32, f32), moved: bool },
    Node { id: String, last: (f32, f32), moved: bool },
}

/// The open graph view (REQ-GRPH-1 to 8): its data, the layout of its nodes, the node under the pointer and
/// whether the list is shown rather than the map.
struct GraphView {
    data: GraphData,
    /// Where each node is, from the last layout that finished (REQ-GRPH-3).
    positions: Positions,
    hovered: Option<String>,
    list: bool,
    /// Which notes the graph shows: the whole vault or the neighbourhood of one (REQ-GRPH-2).
    scope: graphview::Scope,
    /// Counts layout requests, so a layout that finishes late is not applied over a newer one (REQ-GRPH-4).
    generation: u64,
    /// Stops the layout that is running, when a newer one starts or the graph closes (REQ-GRPH-3).
    cancel: CancelToken,
    /// A layout is running on a worker thread (REQ-GRPH-3).
    pending: bool,
    /// Pan and zoom of the map (REQ-GRPH-6).
    viewport: Viewport,
    /// Nodes the user dragged, in layout units. They are kept across refreshes (REQ-GRPH-6).
    pins: std::collections::BTreeMap<String, Point>,
    /// The node the keyboard steps around, and the node it is on (REQ-GRPH-8).
    anchor: Option<String>,
    focus: Option<String>,
    /// The drag in progress, if any (REQ-GRPH-6).
    drag: Option<GraphDrag>,
    /// The index version the graph was last built from (REQ-GRPH-4).
    index_version: u64,
    /// What the user chose to show (REQ-GRPH-1).
    filter: graphfilter::FilterState,
    /// The large-graph default, when it applied to the last build (REQ-GRPH-7).
    notice: Option<LargeGraphNotice>,
    /// The note under the pointer and its first lines, for the hover preview (REQ-GRPH-6).
    preview: Option<(String, String)>,
}

/// Lays a graph out from the previous positions, so nodes that stay keep their place (REQ-GRPH-3, REQ-GRPH-4).
/// Runs on a worker thread; the layout object is created and dropped there.
fn layout_positions(data: &GraphData, previous: &Positions, cancel: &CancelToken) -> Positions {
    let previous = if previous.is_empty() { None } else { Some(previous) };
    let mut layout = new_layout(data, previous, &LayoutOptions::default());
    layout.run(cancel, GRAPH_STEPS);
    layout.positions()
}

/// The cached layout of a graph (REQ-GRPH-7), or `None` when there is none or it is damaged. It is derived data
/// under `.regolith/cache/`, so it is only ever a starting point for the layout.
fn read_layout_cache(root: &std::path::Path, key: &str) -> Option<Positions> {
    let text = std::fs::read_to_string(root.join(graphnav::layout_cache_rel_path(key))).ok()?;
    let positions = positions_from_text(&text);
    (!positions.is_empty()).then_some(positions)
}

/// Writes a finished layout to the cache (REQ-GRPH-7). A failure is ignored: the cache is disposable.
fn write_layout_cache(root: &std::path::Path, key: &str, positions: &Positions) {
    let path = root.join(graphnav::layout_cache_rel_path(key));
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&path, positions_to_text(positions));
}

/// The block settings for a vault (REQ-BLK-3, REQ-QRY-7): the drawing timeout and the default row limit. The vault's
/// `.regolith/settings.toml` is read first, then the user's `settings.toml`, then the defaults. A file that is absent is
/// normal; a file that does not parse is logged and skipped.
fn load_block_settings(root: &std::path::Path, log: &AppLog) -> (Duration, usize) {
    let mut layers: Vec<Box<dyn regolith_markdown_app_model::SettingsDoc>> = Vec::new();
    let paths = [Some(root.join(".regolith").join("settings.toml")), user_settings_path()];
    for path in paths.into_iter().flatten() {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        match regolith_markdown_app_model::parse_settings(&text) {
            Ok(doc) => layers.push(doc),
            Err(e) => log.event("settings", &format!("{} was not read: {e:?}", path.display())),
        }
    }
    layers.push(regolith_markdown_app_model::default_settings());
    let refs: Vec<&dyn regolith_markdown_app_model::SettingsDoc> = layers.iter().map(|l| l.as_ref()).collect();
    let timeout = regolith_markdown_app_model::block_timeout_ms(&refs).map_or(DEFAULT_BLOCK_TIMEOUT, Duration::from_millis);
    let limit = regolith_markdown_app_model::query_limit_default(&refs)
        .unwrap_or(regolith_markdown_blocks::query::DEFAULT_LIMIT);
    (timeout, limit)
}

/// A window point as plain pixels.
fn window_point(p: gpui::Point<gpui::Pixels>) -> (f32, f32) {
    (f32::from(p.x), f32::from(p.y))
}

impl RootView {
    /// Starts a drag of the map or of a node (REQ-GRPH-6).
    fn start_drag(&mut self, drag: GraphDrag) {
        if let Some(g) = self.graph.as_mut() {
            g.drag = Some(drag);
        }
    }

    /// Moves the map, or the dragged node, to the pointer (REQ-GRPH-6). When the left button is no longer down,
    /// the drag ends instead. A moved node is pinned where it lands.
    fn drag_move(&mut self, at: (f32, f32), pressed: bool, cx: &mut Context<Self>) {
        let Some(g) = self.graph.as_mut() else {
            return;
        };
        let Some(drag) = g.drag.take() else {
            return;
        };
        if !pressed {
            cx.notify();
            return;
        }
        let next = match drag {
            GraphDrag::Pan { last, moved } => {
                let (dx, dy) = (at.0 - last.0, at.1 - last.1);
                g.viewport.pan(dx, dy);
                GraphDrag::Pan {
                    last: at,
                    moved: moved || dx != 0.0 || dy != 0.0,
                }
            }
            GraphDrag::Node { id, last, moved } => {
                let fit = graphview::fit(&g.positions, MAP_WIDTH, MAP_HEIGHT, MAP_MARGIN);
                let scale = fit.scale() * g.viewport.zoom;
                let (dx, dy) = ((at.0 - last.0) / scale, (at.1 - last.1) / scale);
                if let Some(slot) = g.positions.iter_mut().find(|(i, _)| *i == id) {
                    slot.1.x += dx;
                    slot.1.y += dy;
                    g.pins.insert(id.clone(), slot.1);
                }
                GraphDrag::Node {
                    id,
                    last: at,
                    moved: moved || dx != 0.0 || dy != 0.0,
                }
            }
        };
        g.drag = Some(next);
        cx.notify();
    }

    /// The explicit "set default fold" command (D92): writes the callout's fold character into the note, so the
    /// default lives in the file. The editor clears the view state for that callout. The edit marks the note dirty
    /// like any other, and is refused in reading mode.
    fn set_callout_default(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        self.editor().update(cx, |ed, cx| ed.set_caret_callout_default(collapsed, cx));
        self.log.event("callout", if collapsed { "default collapsed" } else { "default open" });
        cx.notify();
    }

    /// Moves to the next editing mode: live preview, source, reading, live preview (REQ-ED-1, D91).
    fn cycle_editor_mode(&mut self, cx: &mut Context<Self>) {
        use regolith_markdown_editor_core::EditorMode;
        let next = match self.editor_mode {
            EditorMode::LivePreview => EditorMode::Source,
            EditorMode::Source => EditorMode::Reading,
            EditorMode::Reading => EditorMode::LivePreview,
        };
        self.apply_editor_mode(next, cx);
    }

    /// Applies an editing mode to the editor (REQ-ED-1, D91). Live preview and reading both show the editor's inline
    /// styling, so the note looks rendered. Source turns the styling off and shows the plain text with its markers.
    /// Reading also sets the editor read-only (the vendored read-only patch, D91): no typing, paste, cut, undo or
    /// widget edit can change the note. Selection, caret movement, copy and scrolling still work. Leaving reading
    /// clears the flag. Text, caret and undo history are not touched by any of these calls.
    fn apply_editor_mode(&mut self, mode: regolith_markdown_editor_core::EditorMode, cx: &mut Context<Self>) {
        use regolith_markdown_editor_core::EditorMode;
        let style = self.markdown_style.clone();
        let styled = mode != EditorMode::Source;
        let read_only = mode == EditorMode::Reading;
        self.editor().update(cx, |ed, cx| {
            ed.set_read_only(read_only, cx);
            if styled {
                ed.set_markdown_style(style, cx);
            } else {
                ed.clear_markdown_style(cx);
            }
        });
        self.editor_mode = mode;
        self.log.event("mode", &format!("{mode:?}"));
        let key = match mode {
            EditorMode::LivePreview => "status.mode_live_preview",
            EditorMode::Source => "status.mode_source",
            EditorMode::Reading => "status.mode_reading",
        };
        self.status = self.msg(key);
        cx.notify();
    }

    /// Ends the drag in progress (REQ-GRPH-6).
    fn end_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(g) = self.graph.as_mut() {
            g.drag = None;
        }
        cx.notify();
    }

    /// Zooms the map by `factor` about its centre (REQ-GRPH-6). `[A]` the zoom is about the centre, not the
    /// pointer: the window does not yet map pointer positions into the map's own frame.
    fn graph_zoom(&mut self, factor: f32, cx: &mut Context<Self>) {
        if let Some(g) = self.graph.as_mut() {
            g.viewport.zoom_at(factor, MAP_WIDTH / 2.0, MAP_HEIGHT / 2.0, MAP_WIDTH, MAP_HEIGHT);
        }
        cx.notify();
    }

    /// Moves the keyboard focus to the next node one link away from the anchor (REQ-GRPH-8). With no anchor
    /// yet, the anchor is the local graph's centre, or the first note of a whole-vault graph.
    fn graph_step(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(g) = self.graph.as_mut() else {
            return;
        };
        if g.anchor.is_none() {
            g.anchor = match &g.scope {
                graphview::Scope::Local { centre, .. } => Some(centre.clone()),
                graphview::Scope::Global => g.data.nodes.first().map(|n| n.id.clone()),
            };
        }
        let Some(anchor) = g.anchor.clone() else {
            return;
        };
        let neighbours = graphnav::connected_ids(&g.data, &anchor);
        g.focus = graphnav::step_connected(&neighbours, g.focus.as_deref(), step);
        cx.notify();
    }
}

/// Adds `.regolith/state.toml` to the vault's git exclude list when the vault is a repository (decision 2). Folds and
/// the window layout are per machine, so they should not show as changes to commit. The exclude list only stops new
/// changes: a file git already tracks stays tracked. The device name passed here is not used by this call, so a
/// fixed name is safe.
fn exclude_layout_from_git(root: &std::path::Path, log: &AppLog) {
    let options = regolith_markdown_vcs::VcsOptions { device: "window".to_string(), git_binary: None };
    match regolith_markdown_vcs::detect(root, &options) {
        Ok(Some(mut repo)) => {
            if let Err(e) = repo.ensure_excluded(&["**/.regolith/state.toml"]) {
                log.event("error", &format!("could not exclude state.toml from git: {e:?}"));
            }
        }
        Ok(None) => {}
        Err(e) => log.event("error", &format!("git detection failed: {e:?}")),
    }
}

/// One page's picture as the window drew it, at the zoom it was made for (REQ-PDF-1).
struct PageDrawn {
    zoom_percent: u32,
    width: u32,
    height: u32,
    image: Arc<RenderImage>,
}

/// The PDF open in the pane (REQ-PDF-1): its path, the viewer state, and the pictures already made.
struct PdfPane {
    path: VaultPath,
    view: PdfView,
    images: std::collections::HashMap<usize, PageDrawn>,
    /// What the user has typed into the password field (REQ-PDF-1). Never logged, and cleared after each attempt.
    password: String,
}

/// Turns a page bitmap into the picture the window draws. The bitmap is RGBA and gpui draws BGRA, so red and blue
/// swap. When the window is dark, the page is inverted first (REQ-PDF-1).
fn page_picture(page: &PageImage, dark: bool) -> Option<Arc<RenderImage>> {
    let mut pixels = if dark { dark_invert(&page.rgba) } else { page.rgba.clone() };
    for px in pixels.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    let buffer = image::RgbaImage::from_raw(page.width, page.height, pixels)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

struct RootView {
    vault: Option<Box<dyn Vault>>,
    /// The vault's folder. `.regolith/state.toml` (REQ-ED-13) is kept beneath it.
    vault_root: PathBuf,
    /// The PDF in the pane, when one is open (REQ-PDF-1).
    pdf: Option<PdfPane>,
    /// The window is dark: PDF pages are inverted (REQ-PDF-1).
    dark: bool,
    /// The index of the vault, which the graph reads (REQ-GRPH-1). `None` when it did not open.
    index: Option<Box<dyn Index>>,
    /// When the index was last brought up to date with the folder (REQ-GRPH-4).
    index_checked: Instant,
    files: Vec<VaultPath>,
    tree: FileTreeState,
    /// The open tabs, each with its own note, editor (undo history and caret), dirty flag and scroll position
    /// (REQ-WIN-5, BV-2, D99). The window always has at least one.
    tabs: TabList<NoteTab>,
    /// The placeholder an empty editor shows, from the catalog.
    placeholder: String,
    /// The editing mode (REQ-ED-1, D91).
    editor_mode: regolith_markdown_editor_core::EditorMode,
    /// The inline-styling palette, kept so that live preview can be turned back on (REQ-ED-1).
    markdown_style: zorite_editor::SyntaxStyle,
    collapsed: BTreeSet<Vec<usize>>,
    palette: Palette,
    catalog: Catalog,
    status: String,
    log: Arc<AppLog>,
    focus: FocusHandle,
    /// Counts edits, so a pending autosave can tell whether anything changed after it was scheduled.
    edit_seq: u64,
    /// The block drawing queue and the finished drawings (shared with the editor's provider).
    blocks: Rc<RefCell<BlockViews>>,
    /// Views of the blocks, by card id, with the height each reserves (read by the editor's provider).
    block_views: Rc<RefCell<HashMap<String, (AnyView, f32)>>>,
    /// The card entities, to update when their drawing changes.
    cards: HashMap<String, Entity<BlockCard>>,
    /// The clicks the block cards queued, performed in `render`.
    block_actions: Rc<RefCell<Vec<CardAction>>>,
    /// The graph view, when it is open (REQ-GRPH-1 to 8). It replaces the note in the middle of the window.
    graph: Option<GraphView>,
    /// The command registry; the local-graph command is registered in it (REQ-GRPH-2, REQ-CMD-1).
    registry: Box<dyn Registry>,
    /// Counts dispatches of the local-graph command (see `graph_registry`).
    graph_requests: Arc<AtomicUsize>,
}

impl RootView {
    /// The active tab. The window always has one: `add_tab` runs at start and whenever the last tab closes.
    fn tab(&self) -> &NoteTab {
        self.tabs.active().map(|t| &t.payload).expect("the window always has an active tab")
    }

    fn tab_mut(&mut self) -> &mut NoteTab {
        self.tabs.active_mut().expect("the window always has an active tab")
    }

    fn editor(&self) -> Entity<EditorState> {
        self.tab().editor.clone()
    }

    fn scroll(&self) -> ScrollHandle {
        self.tab().scroll.clone()
    }

    fn open_ref(&self) -> Option<&OpenNote> {
        self.tab().open.as_ref()
    }

    fn is_dirty(&self) -> bool {
        self.tab().dirty
    }

    /// A new editor for a tab, set up as the other tabs are: the markdown style, the current editing mode, the block
    /// provider and the handlers for its events (REQ-ED-1, REQ-BLK-3).
    fn new_tab_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<EditorState> {
        use regolith_markdown_editor_core::EditorMode;
        let placeholder = self.placeholder.clone();
        let editor = cx.new(|cx| EditorState::new(window, cx).with_placeholder(placeholder));
        let (mode, style) = (self.editor_mode, self.markdown_style.clone());
        editor.update(cx, |ed, cx| {
            ed.set_read_only(mode == EditorMode::Reading, cx);
            if mode != EditorMode::Source {
                ed.set_markdown_style(style, cx);
            } else {
                ed.clear_markdown_style(cx);
            }
        });
        let (queue, views) = (self.blocks.clone(), self.block_views.clone());
        editor.update(cx, |ed, _| {
            ed.set_block_provider(move |kind, source, width| {
                let id = queue.borrow_mut().request(kind, source, f32::from(width).max(1.0) as u32)?;
                let views = views.borrow();
                views.get(&id).map(|(v, h)| (v.clone(), px(*h)))
            });
        });
        cx.subscribe(&editor, |this: &mut RootView, source, event: &EditorEvent, cx| {
            this.log.event("editor", event_name(event));
            match event {
            EditorEvent::Changed => {
                if let Some(tab) = this.tabs.tabs_mut().iter_mut().find(|t| t.payload.editor == *source) {
                    tab.payload.dirty = true;
                }
                this.refresh_outline(cx);
                this.schedule_autosave(cx);
                cx.notify();
            }
            EditorEvent::SelectionChanged => cx.notify(),
            EditorEvent::OpenWikiLink(target) => this.follow_wiki_link(target.as_ref(), cx),
            EditorEvent::OpenLink(url) => {
                // Web addresses go to the system; a link to a note in the vault opens it.
                let url: &str = url.as_ref();
                if url.starts_with("http://") || url.starts_with("https://") {
                    cx.open_url(url);
                } else if url.ends_with(".md") {
                    this.click_file(url, cx);
                }
            }
            _ => {}
            }
        })
        .detach();
        editor
    }

    /// Adds a tab with an empty note and makes it the active one.
    fn add_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> TabId {
        let editor = self.new_tab_editor(window, cx);
        let id = self.tabs.open(NoteTab { open: None, editor, dirty: false, scroll: ScrollHandle::new() });
        self.after_tab_change(window, cx);
        id
    }

    /// Leaving the active tab: its unsaved text is written first (REQ-ED-3). Returns false, and keeps the tab in place,
    /// when the text cannot be written.
    fn leave_active_tab(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.is_dirty() {
            return true;
        }
        self.save(cx);
        if self.is_dirty() {
            let name = self.open_ref().map(|o| o.path.file_name().to_string()).unwrap_or_default();
            self.status = self.msgf("status.unsaved_kept", &[("name", &name)]);
            cx.notify();
            return false;
        }
        true
    }

    /// What changes with the active tab: the PDF pane closes, the outline and folds follow the note, and the editor
    /// takes the keyboard.
    fn after_tab_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pdf = None;
        self.collapsed.clear();
        self.refresh_outline(cx);
        self.follow_active_note(cx);
        self.editor().update(cx, |ed, cx| ed.focus(window, cx));
        cx.notify();
    }

    /// Makes another tab active (REQ-WIN-5). The current tab is saved first.
    fn switch_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.active().map(|t| t.id) == Some(id) {
            return;
        }
        if !self.leave_active_tab(cx) {
            return;
        }
        if self.tabs.activate(id) {
            self.after_tab_change(window, cx);
        }
    }

    /// Opens a new tab with an empty note (REQ-WIN-5).
    fn new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.leave_active_tab(cx) {
            return;
        }
        self.add_tab(window, cx);
        self.log.event("tab", "new");
    }

    /// Closes a tab. Closing the active tab saves it first; the tab can be reopened (BV-2). The last tab closing leaves
    /// a new empty one, so the window always has a tab.
    fn close_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let is_active = self.tabs.active().map(|t| t.id) == Some(id);
        if is_active && !self.leave_active_tab(cx) {
            return;
        }
        if !self.tabs.close(id) {
            return;
        }
        self.log.event("tab", "closed");
        if self.tabs.is_empty() {
            self.add_tab(window, cx);
        } else if is_active {
            self.after_tab_change(window, cx);
        }
        cx.notify();
    }

    /// Reopens the most recently closed tab, with its text, caret and undo history (BV-2).
    fn reopen_closed_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.leave_active_tab(cx) {
            return;
        }
        if self.tabs.reopen_closed().is_some() {
            self.log.event("tab", "reopened");
            self.after_tab_change(window, cx);
        }
    }

    /// Opens a graph node's note in a new tab (REQ-GRPH-6, modifier-click).
    fn open_graph_node_in_new_tab(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let is_note = self
            .graph
            .as_ref()
            .and_then(|g| g.data.nodes.iter().find(|n| n.id == id))
            .is_some_and(|n| n.kind == NodeKind::Note);
        if is_note {
            self.close_graph();
            if self.leave_active_tab(cx) {
                self.add_tab(window, cx);
            }
            self.open_target(&RowTarget::Note { path: id.to_string() }, window, cx);
        } else {
            self.log.event("graph", "node is not a note; nothing opens");
        }
        cx.notify();
    }

    /// The tab bar above the note: one button per tab, with its unsaved mark and a close button, and a button for a new
    /// tab (REQ-WIN-5, BV-2).
    fn tab_bar(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let active_id = self.tabs.active().map(|t| t.id);
        let untitled = self.msg("tab.untitled");
        let unsaved_mark = self.msg("tab.unsaved_mark");
        let close_mark = self.msg("tab.close_mark");
        let close_label = self.msg("tab.close");
        let new_mark = self.msg("tab.new_mark");
        let new_label = self.msg("tab.new");
        let tab_items: Vec<AnyElement> = self
            .tabs
            .tabs()
            .iter()
            .enumerate()
            .map(|(i, tab)| {
                let id = tab.id;
                let is_active = active_id == Some(id);
                let name = tab
                    .payload
                    .open
                    .as_ref()
                    .map(|o| o.path.file_name().to_string())
                    .unwrap_or_else(|| untitled.clone());
                let label = if tab.payload.dirty { format!("{name}{unsaved_mark}") } else { name };
                let title = div()
                    .id(("tab-title", i))
                    .px(px(8.))
                    .py(px(2.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.switch_tab(id, window, cx)))
                    .child(label);
                let close = div()
                    .id(("tab-close", i))
                    .px(px(4.))
                    .cursor_pointer()
                    .aria_label(close_label.clone())
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.close_tab(id, window, cx)))
                    .child(close_mark.clone());
                div()
                    .id(("tab", i))
                    .flex()
                    .flex_row()
                    .items_center()
                    .border_1()
                    .border_color(rgb(p.border))
                    .bg(rgb(if is_active { p.background } else { p.surface }))
                    .text_color(rgb(if is_active { p.text } else { p.muted }))
                    .child(title)
                    .child(close)
                    .into_any_element()
            })
            .collect();
        let new_button = div()
            .id("tab-new")
            .px(px(8.))
            .py(px(2.))
            .cursor_pointer()
            .aria_label(new_label)
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| this.new_tab(window, cx)))
            .child(new_mark);
        div()
            .id("tab-bar")
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .px(px(8.))
            .py(px(4.))
            .border_b_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .children(tab_items)
            .child(new_button)
    }
}

fn event_name(event: &EditorEvent) -> &'static str {
    match event {
        EditorEvent::Changed => "Changed",
        EditorEvent::SelectionChanged => "SelectionChanged",
        EditorEvent::OpenWikiLink(_) => "OpenWikiLink",
        EditorEvent::OpenLink(_) => "OpenLink",
        _ => "other",
    }
}

impl RootView {
    fn new(options: LaunchOptions, log: Arc<AppLog>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let catalog = english_catalog();
        let themes = builtin_themes();
        let wanted = if options.dark { ThemeKind::Dark } else { ThemeKind::Light };
        let theme = themes
            .iter()
            .find(|t| t.kind == wanted)
            .or_else(|| themes.first())
            .cloned()
            .expect("at least one theme ships");
        let palette = palette_of(&theme);
        let placeholder = lookup(&catalog, "editor.placeholder").unwrap_or("").to_string();

        let style = syntax_style(
            &EditorPalette {
                background: palette.background,
                surface: palette.surface,
                text: palette.text,
                muted: palette.muted,
                accent: palette.accent,
                border: palette.border,
                link: palette.link,
                error: palette.error,
            },
            "monospace",
        );
        let markdown_style = style;

        // The editor asks for block views while it lays out; the first request queues the drawing and
        // the view appears on a later tick (the code shows until then).
        // The drawing timeout comes from the settings layers (REQ-BLK-3). Only the defaults are loaded so far.
        let timeout = regolith_markdown_app_model::block_timeout_ms(&[&*regolith_markdown_app_model::default_settings()])
            .map_or(DEFAULT_BLOCK_TIMEOUT, Duration::from_millis);
        let blocks = Rc::new(RefCell::new(BlockViews::new("light", timeout, 64)));
        let (registry, graph_requests) = graph_registry();
        let block_views: Rc<RefCell<HashMap<String, (AnyView, f32)>>> = Rc::new(RefCell::new(HashMap::new()));
        let block_actions = blocks.borrow().actions();
        let mut view = RootView {
            vault_root: options.vault_root.clone(),
            pdf: None,
            dark: options.dark,
            editor_mode: regolith_markdown_editor_core::EditorMode::LivePreview,
            markdown_style,
            vault: None,
            index: None,
            index_checked: Instant::now(),
            files: Vec::new(),
            tree: FileTreeState::default(),
            tabs: TabList::new(),
            placeholder,
            collapsed: BTreeSet::new(),
            palette,
            catalog,
            status: String::new(),
            log,
            focus: cx.focus_handle(),
            edit_seq: 0,
            blocks: blocks.clone(),
            block_views: block_views.clone(),
            graph: None,
            registry,
            graph_requests,
            cards: HashMap::new(),
            block_actions: block_actions.clone(),
        };
        view.add_tab(window, cx);
        view.status = view.msg("status.ready");
        view.log.event(
            "start",
            &format!("vault {} theme {}", options.vault_root.display(), if options.dark { "dark" } else { "light" }),
        );
        let log_path = view.log.path().display().to_string();
        view.status = view.msgf("status.log", &[("path", &log_path)]);
        match open_vault(&options.vault_root, &VaultOptions::default()) {
            Ok(vault) => {
                view.files = vault
                    .list()
                    .map(|entries| {
                        entries
                            .into_iter()
                            .filter(|e| e.kind != FileKind::Folder)
                            .map(|e| e.path)
                            .collect()
                    })
                    .unwrap_or_default();
                view.log.event("vault", &format!("opened, {} files", view.files.len()));
                view.vault = Some(vault);
                // The block settings (REQ-BLK-3, REQ-QRY-7): the vault's settings file and the user's, over the defaults.
        let (timeout, query_limit) = load_block_settings(&options.vault_root, &view.log);
        view.blocks.borrow_mut().configure(timeout, query_limit);
        // The index is what the graph reads. It lives in the vault's `.regolith/cache/index`, derived data.
                let root = options.vault_root.clone();
                match open_index(
                    Box::new(FsSource { root: root.clone(), globs: Vec::new() }),
                    &IndexOptions { cache_dir: Some(root.join(".regolith/cache/index")) },
                ) {
                    Ok(mut index) => {
                        if let Err(e) = index.reconcile() {
                            view.log.event("error", &format!("index update failed: {e:?}"));
                        }
                        view.index = Some(index);
                    }
                    Err(e) => view.log.event("error", &format!("index did not open: {e:?}")),
                }
            }
            Err(e) => {
                view.log.event("error", &format!("vault did not open: {e:?}"));
                view.status = view.msgf("status.vault_failed", &[("reason", &format!("{e:?}"))]);
            }
        }
        // The editor takes the keyboard from the start, so Ctrl+S and typing work before any click.
        view.editor().update(cx, |ed, cx| ed.focus(window, cx));
        // Drawings finish on a worker thread; this tick moves them into the cards (about 20 times a second
        // while anything is pending, and cheap otherwise).
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(50)).await;
                if this.update(cx, |this, cx| this.tick_blocks(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        exclude_layout_from_git(&view.vault_root, &view.log);
        // Folds made just before the window closes are saved (REQ-ED-13, decision 1). The hook runs before the
        // window closes and returns true, so the close is never blocked.
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |_window, cx| {
            weak.update(cx, |this, cx| this.remember_folds(cx)).ok();
            true
        });
        view
    }

    /// Write the note once the keyboard has rested for [`AUTOSAVE_MS`]. Each edit starts a new wait and makes
    /// the earlier one do nothing; a note that was only opened is never written (nothing changed it).
    /// Give the block views the open note's headings, for a `[TOC]` (REQ-TOC-1).
    fn refresh_outline(&self, cx: &mut Context<Self>) {
        let text = self.editor().read(cx).text().to_string();
        let entries: Vec<TocEntry> = scan(&text)
            .headings
            .iter()
            .map(|h| TocEntry { level: h.level, text: h.text.clone(), offset: h.range.start })
            .collect();
        self.blocks.borrow_mut().set_outline(entries);
    }

    /// Perform the clicks the block cards queued: open a row's note, jump to a heading, toggle a task.
    fn perform_block_actions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let queued: Vec<CardAction> = self.block_actions.borrow_mut().drain(..).collect();
        for action in queued {
            match action {
                CardAction::Jump(offset) => self.jump_to(offset, window, cx),
                CardAction::Open(target) => self.open_target(&target, window, cx),
                CardAction::Toggle(task) => self.toggle_block_task(&task, cx),
            }
        }
    }

    /// Open the note of a query row, at its heading or its task (REQ-QRY-10).
    /// The notes, their links and their tags from the index, in the default view (REQ-GRPH-1).
    /// The whole graph of the index, with every kind of node. The view applies its scope and its filter, so the
    /// default still shows notes only (REQ-GRPH-1).
    fn graph_from_index(&self) -> GraphData {
        let Some(index) = self.index.as_deref() else {
            return GraphData::default();
        };
        let notes: Vec<NoteEntry> = index
            .notes()
            .into_iter()
            .map(|info| {
                let links = index
                    .links_from(&info.path)
                    .into_iter()
                    .map(|row| LinkTo {
                        target: row.target,
                        target_text: row.target_text,
                        kind: row.kind,
                    })
                    .collect();
                NoteEntry {
                    path: info.path,
                    title: info.title,
                    tags: info.tags,
                    links,
                }
            })
            .collect();
        graphview::graph_from_notes(&notes)
    }

    /// Opens the graph on the whole vault (REQ-GRPH-1).
    fn open_graph(&mut self, cx: &mut Context<Self>) {
        self.graph = Some(GraphView {
            data: GraphData::default(),
            positions: Vec::new(),
            hovered: None,
            list: false,
            scope: graphview::Scope::Global,
            generation: 0,
            cancel: CancelToken::new(),
            pending: false,
            viewport: Viewport::default(),
            pins: std::collections::BTreeMap::new(),
            anchor: None,
            focus: None,
            drag: None,
            index_version: 0,
            filter: graphfilter::FilterState::new(),
            notice: None,
            preview: None,
        });
        self.refresh_graph(cx);
    }

    /// Changes the graph's filter and brings the graph up to date (REQ-GRPH-1). `change` receives the open note's
    /// folder prefix, so "this folder" keeps the folder the user is reading.
    fn edit_graph_filter(
        &mut self,
        change: impl FnOnce(&mut graphfilter::FilterState, Option<String>),
        cx: &mut Context<Self>,
    ) {
        let folder = self.open_ref().and_then(|o| graphfilter::folder_prefix_of(o.path.as_str()));
        if let Some(g) = self.graph.as_mut() {
            change(&mut g.filter, folder);
        }
        self.refresh_graph(cx);
    }

    /// Makes `id` the node under the pointer and reads its preview (REQ-GRPH-6). Only note nodes have one. The read
    /// is bounded to four lines and 200 characters, and a note that cannot be read has none.
    fn set_graph_hover(&mut self, id: String, cx: &mut Context<Self>) {
        let is_note = self
            .graph
            .as_ref()
            .is_some_and(|g| g.data.nodes.iter().any(|n| n.id == id && n.kind == NodeKind::Note));
        let preview = if is_note {
            self.vault
                .as_ref()
                .and_then(|v| VaultPath::new(&id).ok().and_then(|p| v.read(&p).ok()))
                .map(|file| (id.clone(), graphfilter::preview_excerpt(&String::from_utf8_lossy(&file.bytes), 4, 200)))
        } else {
            None
        };
        if let Some(g) = self.graph.as_mut() {
            g.hovered = Some(id);
            g.preview = preview;
        }
        cx.notify();
    }

    /// Reads the index and lays the open graph out again from its previous positions (REQ-GRPH-3, REQ-GRPH-4).
    /// The index is read here, on the UI thread. The layout runs on a worker thread, and its positions are
    /// applied when it finishes, unless a newer request has been made since.
    fn refresh_graph(&mut self, cx: &mut Context<Self>) {
        let full = self.graph_from_index();
        let version = self.index.as_ref().map_or(0, |i| i.version());
        let Some(g) = self.graph.as_mut() else {
            return;
        };
        let vault_nodes = full.nodes.len();
        let scoped = match &g.scope {
            graphview::Scope::Global => full,
            graphview::Scope::Local {
                centre,
                depth,
                direction,
            } => graphview::local_view(&full, centre, *depth, *direction),
        };
        let (data, notice) = graphfilter::shown_graph(&scoped, vault_nodes, &g.filter, LARGE_GRAPH_NODES);
        g.notice = notice;
        g.index_version = version;
        if !g.positions.is_empty() && graphnav::same_structure(&g.data, &data) {
            // Only labels or tags changed: no node moved, so no layout runs (REQ-GRPH-3, REQ-GRPH-4).
            g.data = data;
            cx.notify();
            return;
        }
        g.data = data.clone();
        g.generation += 1;
        g.cancel.cancel();
        g.cancel = CancelToken::new();
        let token = g.cancel.clone();
        g.pending = true;
        let generation = g.generation;
        let key = graphnav::layout_cache_key(&data);
        let root: Option<std::path::PathBuf> = self.vault.as_ref().map(|v| v.root().to_path_buf());
        // The first layout of a graph starts from its cached positions when there are some (REQ-GRPH-7).
        let mut previous = if g.positions.is_empty() {
            root.as_deref().and_then(|r| read_layout_cache(r, &key)).unwrap_or_default()
        } else {
            g.positions.clone()
        };
        for (id, pinned) in &g.pins {
            if let Some(slot) = previous.iter_mut().find(|(i, _)| i == id) {
                slot.1 = *pinned;
            }
        }
        cx.notify();
        let task = cx
            .background_executor()
            .spawn(async move { layout_positions(&data, &previous, &token) });
        let cache_root = root;
        cx.spawn(async move |this, cx| {
            let positions = task.await;
            if let Some(r) = cache_root.as_deref() {
                write_layout_cache(r, &key, &positions);
            }
            this.update(cx, |this, cx| {
                if let Some(g) = this.graph.as_mut()
                    && g.generation == generation
                {
                    g.positions = positions;
                    g.pending = false;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Switches the graph between the whole vault and the neighbourhood of the open note (REQ-GRPH-2).
    fn toggle_local(&mut self, cx: &mut Context<Self>) {
        let centre = self.open_ref().map(|o| o.path.as_str().to_string());
        let Some(g) = self.graph.as_mut() else {
            return;
        };
        let next = match g.scope.clone() {
            graphview::Scope::Local { .. } => graphview::Scope::Global,
            graphview::Scope::Global => match centre {
                Some(centre) => graphview::Scope::Local {
                    centre,
                    depth: 1,
                    direction: Direction::Both,
                    pinned: false,
                },
                None => return,
            },
        };
        g.scope = next;
        self.refresh_graph(cx);
    }

    /// A local graph follows the open note: when another note opens, its neighbourhood is laid out (REQ-GRPH-2).
    fn follow_active_note(&mut self, cx: &mut Context<Self>) {
        let Some(centre) = self.open_ref().map(|o| o.path.as_str().to_string()) else {
            return;
        };
        let Some(g) = self.graph.as_mut() else {
            return;
        };
        let graphview::Scope::Local {
            centre: current,
            pinned,
            ..
        } = &mut g.scope
        else {
            return;
        };
        if *pinned || *current == centre {
            return;
        }
        *current = centre;
        self.refresh_graph(cx);
    }

    /// Opens the note a graph node stands for and closes the graph. Ghosts and attachments open nothing.
    fn open_graph_node(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let is_note = self
            .graph
            .as_ref()
            .and_then(|g| g.data.nodes.iter().find(|n| n.id == id))
            .is_some_and(|n| n.kind == NodeKind::Note);
        if is_note {
            self.close_graph();
            self.open_target(&RowTarget::Note { path: id.to_string() }, window, cx);
        } else {
            self.log.event("graph", "node is not a note; nothing opens");
        }
        cx.notify();
    }

    /// Closes the graph and stops any layout still running (REQ-GRPH-3).
    fn close_graph(&mut self) {
        if let Some(g) = self.graph.take() {
            g.cancel.cancel();
        }
    }

    /// Changes the local graph's depth, direction or pin, then lays it out again (REQ-GRPH-2).
    fn change_local(&mut self, cx: &mut Context<Self>, change: fn(&mut graphview::Scope)) {
        if let Some(g) = self.graph.as_mut() {
            change(&mut g.scope);
        }
        self.refresh_graph(cx);
    }

    /// Runs the local-graph command through the registry (REQ-CMD-1). It is enabled while a note is open.
    fn run_graph_command(&mut self, cx: &mut Context<Self>) {
        let flags: &[&str] = if self.open_ref().is_some() { &["note.open"] } else { &[] };
        let context = regolith_markdown_app_model::Context::with(flags);
        let before = self.graph_requests.load(Ordering::SeqCst);
        if self
            .registry
            .dispatch(graphview::LOCAL_GRAPH_COMMAND, &context, Surface::Hotkey)
            .is_err()
        {
            self.log.event("command", "the local graph needs an open note");
            return;
        }
        if self.graph_requests.load(Ordering::SeqCst) != before {
            self.show_local_graph(cx);
        }
    }

    /// Shows the local graph of the open note, opening the graph first if it is closed (REQ-GRPH-2).
    fn show_local_graph(&mut self, cx: &mut Context<Self>) {
        if self.graph.is_none() {
            self.open_graph(cx);
        }
        let whole_vault = matches!(self.graph.as_ref().map(|g| &g.scope), Some(graphview::Scope::Global));
        if whole_vault {
            self.toggle_local(cx);
        }
    }

    /// The depth, direction and pin controls of a local graph (REQ-GRPH-2). None for the whole vault.
    fn local_controls(&self, view: &GraphView, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        let graphview::Scope::Local {
            depth,
            direction,
            pinned,
            ..
        } = &view.scope
        else {
            return None;
        };
        let (depth, direction, pinned) = (*depth, *direction, *pinned);
        let less = div()
            .id("graph-less")
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.change_local(cx, |s| {
                    if let graphview::Scope::Local { depth, .. } = s {
                        *depth = depth.saturating_sub(1).max(1);
                    }
                });
            }))
            .child(self.msg("graph.less"));
        let more = div()
            .id("graph-more")
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.change_local(cx, |s| {
                    if let graphview::Scope::Local { depth, .. } = s {
                        *depth = (*depth + 1).min(graphview::MAX_DEPTH);
                    }
                });
            }))
            .child(self.msg("graph.more"));
        let depth_label = self.msgf("graph.depth", &[("n", &depth.to_string())]);
        let direction_key = match direction {
            Direction::Both => "graph.both",
            Direction::Outgoing => "graph.outgoing",
            Direction::Incoming => "graph.incoming",
        };
        let direction_button = div()
            .id("graph-direction")
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.change_local(cx, |s| {
                    if let graphview::Scope::Local { direction, .. } = s {
                        *direction = match *direction {
                            Direction::Both => Direction::Outgoing,
                            Direction::Outgoing => Direction::Incoming,
                            Direction::Incoming => Direction::Both,
                        };
                    }
                });
            }))
            .child(self.msg(direction_key));
        let pin_button = div()
            .id("graph-pin")
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if pinned { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.change_local(cx, |s| {
                    if let graphview::Scope::Local { pinned, .. } = s {
                        *pinned = !*pinned;
                    }
                });
            }))
            .child(self.msg(if pinned { "graph.unpin" } else { "graph.pin" }));
        Some(
            div()
                .flex()
                .flex_row()
                .gap_2()
                .child(less)
                .child(div().px(px(6.)).child(depth_label))
                .child(more)
                .child(direction_button)
                .child(pin_button)
                .into_any_element(),
        )
    }

    /// The graph in place of the note (REQ-GRPH-3 to 8): a header with the map and list switch and close,
    /// then the view.
    fn graph_pane(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(view) = self.graph.as_ref() else {
            return div().into_any_element();
        };
        let list = view.list;
        let map_button = div()
            .id("graph-map")
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if list { p.surface } else { p.border }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                if let Some(g) = this.graph.as_mut() {
                    g.list = false;
                }
                cx.notify();
            }))
            .child(self.msg("graph.map"));
        let list_button = div()
            .id("graph-list")
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if list { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                if let Some(g) = this.graph.as_mut() {
                    g.list = true;
                }
                cx.notify();
            }))
            .child(self.msg("graph.list"));
        let close_button = div()
            .id("graph-close")
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.close_graph();
                cx.notify();
            }))
            .child(self.msg("graph.close"));
        let local = matches!(view.scope, graphview::Scope::Local { .. });
        let local_button = div()
            .id("graph-local")
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if local { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.toggle_local(cx);
            }))
            .child(self.msg(if local { "graph.whole" } else { "graph.local" }));
        let status = if view.pending {
            self.msg("graph.laying_out")
        } else if let Some(n) = &view.notice {
            self.msgf("graph.large_notice", &[("nodes", &n.nodes.to_string())])
        } else {
            String::new()
        };
        let controls = self.local_controls(view, cx);
        let orphans_on = view.filter.orphans;
        let attachments_on = view.filter.attachments;
        let unresolved_on = view.filter.unresolved;
        let folder_on = view.filter.folder.is_some();
        let orphans_button = div()
            .id("graph-filter-orphans")
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if orphans_on { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.edit_graph_filter(|f, _| f.orphans = !f.orphans, cx);
            }))
            .aria_label(self.msg("graph.filter_orphans"))
            .child(self.msg("graph.filter_orphans"));
        let attachments_button = div()
            .id("graph-filter-attachments")
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if attachments_on { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.edit_graph_filter(|f, _| f.attachments = !f.attachments, cx);
            }))
            .aria_label(self.msg("graph.filter_attachments"))
            .child(self.msg("graph.filter_attachments"));
        let unresolved_button = div()
            .id("graph-filter-unresolved")
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if unresolved_on { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.edit_graph_filter(|f, _| f.unresolved = !f.unresolved, cx);
            }))
            .aria_label(self.msg("graph.filter_unresolved"))
            .child(self.msg("graph.filter_unresolved"));
        let folder_button = div()
            .id("graph-filter-folder")
            .px(px(10.))
            .py(px(2.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if folder_on { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.edit_graph_filter(|f, folder| f.folder = if f.folder.is_some() { None } else { folder }, cx);
            }))
            .aria_label(self.msg("graph.filter_folder"))
            .child(self.msg("graph.filter_folder"));
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px(px(12.))
            .py(px(6.))
            .border_b_1()
            .border_color(rgb(p.border))
            .child(div().flex_1().child(self.msg("graph.title")))
            .child(div().child(status))
            .children(controls)
            .child(orphans_button)
            .child(attachments_button)
            .child(unresolved_button)
            .child(folder_button)
            .child(map_button)
            .child(list_button)
            .child(local_button)
            .child(close_button);
        let body = if list {
            self.graph_list(cx)
        } else {
            self.graph_map(cx)
        };
        let preview_text = view.preview.as_ref().map(|(_, text)| text.clone()).unwrap_or_default();
        let preview_row = div().px(px(12.)).py(px(4.)).child(preview_text);
        div()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .text_color(rgb(p.text))
            .child(header)
            .child(preview_row)
            .child(body)
            .into_any_element()
    }

    /// The map (REQ-GRPH-4 to 7): the links as lines on a canvas, then a circle and a label for each node.
    /// Hovering a node lights its links and dims the rest; a click on a note opens it.
    fn graph_map(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(view) = self.graph.as_ref() else {
            return div().into_any_element();
        };
        let data = &view.data;
        let positions: &Positions = &view.positions;
        let at: std::collections::HashMap<&str, Point> =
            positions.iter().map(|(id, pt)| (id.as_str(), *pt)).collect();
        let fit = graphview::fit(positions, MAP_WIDTH, MAP_HEIGHT, MAP_MARGIN);
        let vp = view.viewport;
        // Where every node is on the map, after the pan and zoom (REQ-GRPH-6). None for a node with no position.
        let screen: Vec<Option<(f32, f32)>> = data
            .nodes
            .iter()
            .map(|n| {
                at.get(n.id.as_str()).map(|pt| {
                    let (x, y) = fit.to_view(*pt);
                    vp.to_screen(x, y, MAP_WIDTH, MAP_HEIGHT)
                })
            })
            .collect();
        let index: std::collections::HashMap<&str, usize> =
            data.nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), i)).collect();
        let mut degree: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for e in &data.edges {
            *degree.entry(e.from.as_str()).or_default() += 1;
            *degree.entry(e.to.as_str()).or_default() += 1;
        }
        let radii: Vec<f32> = data
            .nodes
            .iter()
            .map(|n| radius(degree.get(n.id.as_str()).copied().unwrap_or(0)))
            .collect();
        // Only the nodes on screen are drawn (REQ-GRPH-5). A node is kept when its circle can reach the view.
        let placed: Vec<usize> = (0..data.nodes.len()).filter(|&i| screen[i].is_some()).collect();
        let placed_pts: Vec<(f32, f32)> = placed.iter().filter_map(|&i| screen[i]).collect();
        let pad = radii.iter().copied().fold(0.0_f32, f32::max) + 4.0;
        let shown: std::collections::HashSet<usize> =
            graphnav::visible_indices(&placed_pts, MAP_WIDTH, MAP_HEIGHT, pad)
                .into_iter()
                .map(|k| placed[k])
                .collect();
        let hovered = view.hovered.as_deref();
        let near: std::collections::HashSet<&str> = match hovered {
            Some(h) => std::iter::once(h)
                .chain(data.edges.iter().filter_map(|e| {
                    if e.from == h {
                        Some(e.to.as_str())
                    } else if e.to == h {
                        Some(e.from.as_str())
                    } else {
                        None
                    }
                }))
                .collect(),
            None => std::collections::HashSet::new(),
        };
        // The links, in map pixels, that may be on screen, with the colour each is drawn in.
        let mut lines: Vec<(f32, f32, f32, f32, u32)> = Vec::new();
        for e in &data.edges {
            let (Some(ia), Some(ib)) = (index.get(e.from.as_str()), index.get(e.to.as_str())) else {
                continue;
            };
            let (Some(a), Some(b)) = (screen[*ia], screen[*ib]) else {
                continue;
            };
            if !graphnav::segment_may_be_visible(a, b, MAP_WIDTH, MAP_HEIGHT, 0.0) {
                continue;
            }
            let lit = hovered.is_some_and(|h| e.from == h || e.to == h);
            lines.push((a.0, a.1, b.0, b.1, if lit { p.accent } else { p.border }));
        }
        let links = canvas(
            |_bounds, _window, _cx| (),
            move |_bounds, _state, window, _cx| {
                for (x1, y1, x2, y2, colour) in lines {
                    let mut path = PathBuilder::stroke(px(1.));
                    path.move_to(point(px(x1), px(y1)));
                    path.line_to(point(px(x2), px(y2)));
                    if let Ok(path) = path.build() {
                        window.paint_path(path, rgb(colour));
                    }
                }
            },
        )
        .absolute()
        .size_full();
        let mut layer: Vec<AnyElement> = vec![links.into_any_element()];
        // Labels fade in with zoom (REQ-GRPH-5). At the hidden end they are not drawn at all.
        let label_opacity = graphnav::label_alpha(vp.zoom);
        for (i, node) in data.nodes.iter().enumerate() {
            let Some((sx, sy)) = screen[i] else {
                continue;
            };
            if !shown.contains(&i) {
                continue;
            }
            let r = radii[i];
            let base = match node.kind {
                NodeKind::Note => p.text,
                NodeKind::Attachment | NodeKind::Ghost => p.muted,
                NodeKind::Tag => p.link,
            };
            let focused = view.focus.as_deref() == Some(node.id.as_str());
            let dimmed = hovered.is_some() && !near.contains(node.id.as_str()) && !focused;
            let colour = if focused {
                p.accent
            } else if dimmed {
                p.border
            } else {
                base
            };
            let label_colour = if dimmed { p.muted } else { p.text };
            let click_id = node.id.clone();
            let hover_id = node.id.clone();
            let down_id = node.id.clone();
            layer.push(
                div()
                    .id(("graph-node", i))
                    .absolute()
                    .left(px(sx - r))
                    .top(px(sy - r))
                    .w(px(2.0 * r))
                    .h(px(2.0 * r))
                    .rounded_full()
                    .bg(rgb(colour))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                        // A press on a node drags that node, and does not also drag the map.
                        cx.stop_propagation();
                        this.start_drag(GraphDrag::Node {
                            id: down_id.clone(),
                            last: window_point(ev.position),
                            moved: false,
                        });
                        cx.notify();
                    }))
                    .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _window, cx| {
                        if this.graph.as_ref().is_some_and(|g| g.hovered.as_deref() != Some(hover_id.as_str())) {
                            this.set_graph_hover(hover_id.clone(), cx);
                        }
                    }))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        // A press that moved is the end of a drag, not a click.
                        if let ClickEvent::Mouse(m) = ev {
                            let (a, b) = (window_point(m.down.position), window_point(m.up.position));
                            if (a.0 - b.0).hypot(a.1 - b.1) > 4.0 {
                                return;
                            }
                        }
                        let m = ev.modifiers();
                        match graphnav::click_action(m.control || m.platform, m.shift, m.alt) {
                            ClickAction::Open => this.open_graph_node(&click_id, window, cx),
                            ClickAction::NewTab => this.open_graph_node_in_new_tab(&click_id, window, cx),
                            other => {
                                // Splits and extra windows are not built yet: the note opens in place.
                                this.log.event("graph", &format!("{other:?} is not built yet; the note opens in place"));
                                this.open_graph_node(&click_id, window, cx);
                            }
                        }
                    }))
                    .into_any_element(),
            );
            if label_opacity > 0.0 {
                layer.push(
                    div()
                        .absolute()
                        .left(px(sx + r + 4.0))
                        .top(px(sy - 8.0))
                        .text_color(rgb(label_colour))
                        .whitespace_nowrap()
                        .opacity(label_opacity)
                        .child(node.label.clone())
                        .into_any_element(),
                );
            }
        }
        div()
            .flex_1()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, _window, _cx| {
                this.start_drag(GraphDrag::Pan {
                    last: window_point(ev.position),
                    moved: false,
                });
            }))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                this.drag_move(window_point(ev.position), ev.pressed_button == Some(MouseButton::Left), cx);
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                this.end_drag(cx);
            }))
            .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _window, cx| {
                // Scrolling up zooms in. A line is treated as 16 pixels.
                let dy = f32::from(ev.delta.pixel_delta(px(16.)).y);
                this.graph_zoom((1.0 + dy * 0.002).clamp(0.5, 2.0), cx);
            }))
            .child(div().relative().w(px(MAP_WIDTH)).h(px(MAP_HEIGHT)).children(layer))
            .into_any_element()
    }

    /// The list (REQ-GRPH-8): each node with its count of links and the notes it links to, most linked first.
    fn graph_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(view) = self.graph.as_ref() else {
            return div().into_any_element();
        };
        let rows: Vec<AnyElement> = list_view(&view.data)
            .into_iter()
            .enumerate()
            .map(|(i, row)| {
                let id = row.id.clone();
                div()
                    .id(("graph-row", i))
                    .flex()
                    .flex_row()
                    .gap_2()
                    .px(px(12.))
                    .py(px(3.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.open_graph_node(&id, window, cx);
                    }))
                    .child(div().flex_1().child(row.label.clone()))
                    .child(div().child(row.degree.to_string()))
                    .children(row.neighbors.iter().map(|n| div().child(n.clone())))
                    .into_any_element()
            })
            .collect();
        div()
            .id("graph-list")
            .flex_1()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .children(rows)
            .into_any_element()
    }

    fn open_target(&mut self, target: &RowTarget, window: &mut Window, cx: &mut Context<Self>) {
        match target {
            RowTarget::Note { path } => self.click_file(path, cx),
            RowTarget::Line { path, heading } => {
                self.click_file(path, cx);
                let text = self.editor().read(cx).text().to_string();
                if let Some(h) = scan(&text).headings.iter().find(|h| &h.text == heading) {
                    let offset = h.range.start;
                    self.jump_to(offset, window, cx);
                }
            }
            RowTarget::Task(task) => {
                self.click_file(&task.path, cx);
                self.jump_to(task.line_start, window, cx);
            }
            _ => self.log.event("block", "this row has nothing to open"),
        }
    }

    /// Toggle a task from a query card, by the verified edit (REQ-TASK-6). The note is written
    /// through the vault's fingerprint check, so a note changed on disk is never overwritten.
    fn toggle_block_task(&mut self, task: &IndexedTask, cx: &mut Context<Self>) {
        let Ok(vp) = VaultPath::new(&task.path) else {
            self.log.event("task", "toggle refused: the task's note path is not valid");
            return;
        };
        let open_here = self.open_ref().is_some_and(|o| o.path == vp);
        if open_here && self.is_dirty() {
            self.log.event("task", "toggle refused: the note has unsaved edits; save it, then toggle again");
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let today = Clock::from_unix(now, 0, Weekday::Monday).today;
        let Some(vault) = self.vault.as_mut() else {
            self.log.event("task", "toggle refused: no vault is open");
            return;
        };
        let file = match vault.read(&vp) {
            Ok(file) => file,
            Err(e) => {
                self.log.event("task", &format!("toggle refused: {e:?}"));
                return;
            }
        };
        let bytes = match toggle_task_bytes(&file.bytes, task, today) {
            Ok(bytes) => bytes,
            Err(msg) => {
                self.log.event("task", &msg);
                return;
            }
        };
        match vault.save(&vp, &bytes, Some(&file.fingerprint)) {
            Ok(SaveOutcome::Saved(_)) => {
                self.log.event("task", &format!("toggled line {} of {}", task.line + 1, task.path));
                if open_here {
                    self.open_note(&vp, cx);
                }
            }
            Ok(SaveOutcome::Conflict { .. }) => {
                self.log.event("task", "toggle not written: the note changed on disk; refresh and try again");
            }
            Err(e) => self.log.event("task", &format!("toggle not written: {e:?}")),
        }
    }

    /// Start new block drawings, create their card views, and move finished drawings into the cards.
    /// Brings an open graph up to date with the folder (REQ-GRPH-4). While the graph is open, the index is
    /// brought up to date every few seconds, so a note changed outside the app shows in the graph. The graph is
    /// laid out again only when the index changed.
    fn poll_graph_index(&mut self, cx: &mut Context<Self>) {
        if self.graph.is_none() || self.index.is_none() || self.index_checked.elapsed() < GRAPH_CHECK_EVERY {
            return;
        }
        self.index_checked = Instant::now();
        if let Some(index) = self.index.as_mut() {
            let _ = index.reconcile();
        }
        let version = self.index.as_ref().map_or(0, |i| i.version());
        let stale = self.graph.as_ref().is_some_and(|g| g.index_version != version);
        if stale {
            self.refresh_graph(cx);
        }
    }

    fn tick_blocks(&mut self, cx: &mut Context<Self>) {
        self.poll_graph_index(cx);
        let new = self.blocks.borrow_mut().take_new_requests();
        let had_new = !new.is_empty();
        let refreshing_label = lookup(&self.catalog, "blocks.refreshing").unwrap_or("").to_string();
        for req in new {
            let state = self
                .blocks
                .borrow()
                .card(&req.id)
                .cloned()
                .unwrap_or_else(|| CardState::placeholder(req.height));
            let actions = Rc::clone(&self.block_actions);
            let card_id = SharedString::from(req.id.clone());
            let entity = cx.new(|_| BlockCard { id: card_id, state, actions, refreshing_label: refreshing_label.clone() });
            let height = req.height;
            self.block_views
                .borrow_mut()
                .insert(req.id.clone(), (AnyView::from(entity.clone()), height));
            self.cards.insert(req.id, entity);
        }
        if had_new {
            // The editor lays out again so the new views are placed.
            self.editor().update(cx, |_, cx| cx.notify());
        }
        let now = Instant::now();
        let changed = self.blocks.borrow_mut().pump(now);
        for id in changed {
            let state = self.blocks.borrow().card(&id).cloned();
            if let (Some(state), Some(entity)) = (state, self.cards.get(&id)) {
                entity.update(cx, |card, cx| {
                    card.state = state;
                    cx.notify();
                });
            }
        }
    }

    fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        self.edit_seq += 1;
        let seq = self.edit_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(AUTOSAVE_MS)).await;
            this.update(cx, |this, cx| {
                if this.edit_seq == seq && this.dirty {
                    this.log.event("autosave", "the keyboard rested; saving");
                    this.save(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn msg(&self, id: &str) -> String {
        lookup(&self.catalog, id).unwrap_or(id).to_string()
    }

    fn msgf(&self, id: &str, args: &[(&str, &str)]) -> String {
        format_message(lookup(&self.catalog, id).unwrap_or(id), args)
    }

    /// Keeps the fold state of the open note (headings and callouts) in `.regolith/state.toml` (REQ-ED-13, D92). It runs before the note's
    /// text is replaced and before the note is saved. Nothing is written when the folds are unchanged. A failure
    /// is logged and does not stop the note from opening: a fold is view state, not the user's text.
    fn remember_folds(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.open_ref().map(|o| o.path.clone()) else {
            return;
        };
        let editor = self.editor().read(cx);
        let state = foldstore::NoteFoldState {
            headings: editor.folded_headings(),
            callouts: editor
                .callout_folds()
                .into_iter()
                .map(|(key, collapsed)| CalloutFold { key, collapsed })
                .collect(),
        };
        if let Err(reason) = foldstore::save_folds(&self.vault_root, &path, state) {
            self.log.event("error", &format!("fold state of {} not saved: {reason}", path.as_str()));
        }
    }

    /// Opens a PDF in the pane (REQ-PDF-1, REQ-PDF-2). The bytes come from the vault, and the decoder is the hayro
    /// backend, reached only through the `pdf-core` trait. A file that cannot be shown is still opened in the pane,
    /// which then gives the reason.
    fn open_pdf(&mut self, path: &VaultPath, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.as_ref() else {
            return;
        };
        let name = path.file_name().to_string();
        match vault.read(path) {
            Ok(file) => {
                let view = PdfView::open(&HayroBackend, &file.bytes, None);
                let state = if view.failure().is_some() { "not open" } else { "open" };
                self.log.event("open", &format!("pdf {name}: {state}"));
                self.pdf = Some(PdfPane {
                    path: path.clone(),
                    view,
                    images: std::collections::HashMap::new(),
                    password: String::new(),
                });
                self.status = self.msgf("status.opened", &[("name", &name)]);
            }
            Err(e) => {
                self.log.event("error", &format!("reading {name}: {e:?}"));
                self.status = self.msgf("status.save_failed", &[("name", &name), ("reason", &format!("{e:?}"))]);
            }
        }
        cx.notify();
    }

    /// Whether the open PDF is waiting for a password (REQ-PDF-1).
    fn pdf_is_locked(&self) -> bool {
        self.pdf.as_ref().is_some_and(|pane| {
            matches!(pane.view.failure(), Some(PdfFailure::PasswordRequired | PdfFailure::WrongPassword))
        })
    }

    /// Open the locked PDF again with the typed password (REQ-PDF-1). The field is cleared either way, and the
    /// password is not written to the log: only the outcome is.
    fn retry_pdf_password(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = self.pdf.as_mut() else {
            return;
        };
        let password = std::mem::take(&mut pane.password);
        if password.is_empty() {
            return;
        }
        let path = pane.path.clone();
        let name = path.file_name().to_string();
        let Some(vault) = self.vault.as_ref() else {
            return;
        };
        let bytes = match vault.read(&path) {
            Ok(file) => file.bytes,
            Err(e) => {
                self.log.event("error", &format!("reading {name}: {e:?}"));
                return;
            }
        };
        let view = PdfView::open(&HayroBackend, &bytes, Some(password.as_str()));
        let state = match view.failure() {
            None => "open",
            Some(PdfFailure::WrongPassword) => "wrong password",
            Some(_) => "not open",
        };
        self.log.event("open", &format!("pdf {name} with a password: {state}"));
        if let Some(pane) = self.pdf.as_mut() {
            pane.view = view;
            pane.images.clear();
        }
        cx.notify();
    }

    /// The PDF viewer pane (REQ-PDF-1): a header with zoom, fit and close, then the pages in view, or the reason the
    /// file is not open. Page pictures come from the backend's bitmaps, made once per zoom (REQ-PDF-2).
    fn pdf_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let dark = self.dark;
        let size = window.viewport_size();
        let zoom_out_label = self.msg("pdf.zoom_out");
        let zoom_in_label = self.msg("pdf.zoom_in");
        let fit_label = self.msg("pdf.fit_width");
        let close_label = self.msg("pdf.close");
        let password_label = self.msg("pdf.password_required");
        let wrong_label = self.msg("pdf.wrong_password");
        let failed_label = self.msg("pdf.failed");
        let field_label = self.msg("pdf.password_field");
        let hint_label = self.msg("pdf.password_hint");
        let Some(pane) = self.pdf.as_mut() else {
            return div().into_any_element();
        };
        pane.view.set_viewport(f32::from(size.width) * 0.7, f32::from(size.height) - 120.0);
        // REQ-WIN-11: this window's scale factor, so a page on a HiDPI monitor is drawn sharp.
        pane.view.set_device_scale(window.scale_factor());
        let name = pane.path.file_name().to_string();
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px(px(12.))
            .py(px(6.))
            .border_b_1()
            .border_color(rgb(p.border))
            .child(div().flex_1().child(name))
            .child(
                div()
                    .id("pdf-zoom-out")
                    .px(px(10.))
                    .py(px(2.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        if let Some(pane) = this.pdf.as_mut() {
                            pane.view.zoom_out();
                        }
                        cx.notify();
                    }))
                    .aria_label(zoom_out_label.clone())
                    .child(zoom_out_label),
            )
            .child(
                div()
                    .id("pdf-zoom-in")
                    .px(px(10.))
                    .py(px(2.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        if let Some(pane) = this.pdf.as_mut() {
                            pane.view.zoom_in();
                        }
                        cx.notify();
                    }))
                    .aria_label(zoom_in_label.clone())
                    .child(zoom_in_label),
            )
            .child(
                div()
                    .id("pdf-fit-width")
                    .px(px(10.))
                    .py(px(2.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        if let Some(pane) = this.pdf.as_mut() {
                            let page = pane.view.visible().start;
                            pane.view.fit(page, FitMode::Width);
                        }
                        cx.notify();
                    }))
                    .aria_label(fit_label.clone())
                    .child(fit_label),
            )
            .child(
                div()
                    .id("pdf-close")
                    .px(px(10.))
                    .py(px(2.))
                    .border_1()
                    .border_color(rgb(p.border))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                        this.pdf = None;
                        cx.notify();
                    }))
                    .aria_label(close_label.clone())
                    .child(close_label),
            );
        let masked = "\u{2022}".repeat(pane.password.chars().count());
        let body: AnyElement = match pane.view.failure().cloned() {
            Some(PdfFailure::PasswordRequired | PdfFailure::WrongPassword) => {
                let message = if matches!(pane.view.failure(), Some(PdfFailure::WrongPassword)) {
                    wrong_label
                } else {
                    password_label
                };
                div()
                    .p(px(16.))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(message)
                    .child(field_label)
                    .child(
                        div()
                            .px(px(8.))
                            .py(px(4.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .min_w(px(240.))
                            .child(masked),
                    )
                    .child(hint_label)
                    .into_any_element()
            }
            Some(PdfFailure::Failed { reason, .. }) => {
                div().p(px(16.)).child(failed_label).child(reason).into_any_element()
            }
            None => {
                let heights = pane.view.page_heights();
                let visible = pane.view.visible();
                let scale = pane.view.device_scale();
                let zoom_percent = (pane.view.zoom() * scale * 100.0).round() as u32;
                let top: f32 = heights[..visible.start].iter().sum::<f32>() + PAGE_GAP * visible.start as f32;
                let mut column = div()
                    .id("pdf-pages")
                    .flex()
                    .flex_col()
                    .items_center()
                    .pt(px(top))
                    .gap(px(PAGE_GAP))
                    .overflow_y_scroll()
                    .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _window, cx| {
                        let dy = f32::from(ev.delta.pixel_delta(px(20.)).y);
                        if let Some(pane) = this.pdf.as_mut() {
                            pane.view.scroll_by(-dy);
                        }
                        cx.notify();
                    }));
                for index in visible {
                    let current = pane.images.get(&index).is_some_and(|d| d.zoom_percent == zoom_percent);
                    if !current {
                        if let Some(bitmap) = pane.view.page_bitmap(index) {
                            if let Some(image) = page_picture(&bitmap, dark) {
                                pane.images.insert(
                                    index,
                                    PageDrawn { zoom_percent, width: bitmap.width, height: bitmap.height, image },
                                );
                            }
                        }
                    }
                    if let Some(drawn) = pane.images.get(&index) {
                        // The picture has `scale` pixels per logical unit, so it is drawn at its logical size.
                        column = column.child(
                            img(drawn.image.clone())
                                .w(px(drawn.width as f32 / scale))
                                .h(px(drawn.height as f32 / scale)),
                        );
                    }
                }
                column.into_any_element()
            }
        };
        div()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .text_color(rgb(p.text))
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn open_note(&mut self, path: &VaultPath, cx: &mut Context<Self>) {
        if !self.leave_active_tab(cx) {
            return;
        }
        if path.as_str().to_ascii_lowercase().ends_with(".pdf") {
            self.open_pdf(path, cx);
            return;
        }
        self.pdf = None;
        let Some(vault) = self.vault.as_ref() else {
            return;
        };
        let name = path.file_name().to_string();
        self.log.event("open", path.as_str());
        match vault.read(path) {
            Ok(file) => match String::from_utf8(file.bytes) {
                Ok(text) => {
                    self.remember_folds(cx);
                    self.editor().update(cx, |ed, cx| ed.set_text(text, cx));
                    let state = foldstore::load_folds(&self.vault_root, path);
                    self.editor().update(cx, |ed, cx| {
                        ed.set_folded_headings(state.headings, cx);
                        ed.set_callout_folds(state.callouts.into_iter().map(|c| (c.key, c.collapsed)), cx);
                    });
                    self.refresh_outline(cx);
                    self.tab_mut().open = Some(OpenNote {
                        path: path.clone(),
                        fingerprint: file.fingerprint,
                    });
                    self.tab_mut().dirty = false;
                    self.collapsed.clear();
                    self.follow_active_note(cx);
                    self.status = self.msgf("status.opened", &[("name", &name)]);
                    self.log.event("open", &format!("ok {name}"));
                }
                Err(_) => {
                    self.log.event("error", &format!("{name} is not valid UTF-8"));
                    self.status = self.msgf("status.not_utf8", &[("name", &name)]);
                }
            },
            Err(e) => {
                self.log.event("error", &format!("reading {name}: {e:?}"));
                self.status = self.msgf("status.save_failed", &[("name", &name), ("reason", &format!("{e:?}"))]);
            }
        }
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        self.remember_folds(cx);
        let Some((path, fingerprint)) = self.open_ref().map(|o| (o.path.clone(), o.fingerprint.clone())) else {
            self.log.event("save", "nothing to save: no note is open");
            self.status = self.msg("status.no_note");
            cx.notify();
            return;
        };
        let name = path.file_name().to_string();
        let text = self.editor().read(cx).text().to_string();
        self.log.event("save", &format!("{} : {} bytes, dirty {}", path.as_str(), text.len(), self.is_dirty()));
        let Some(vault) = self.vault.as_mut() else {
            self.log.event("error", "save: no vault is open");
            return;
        };
        match vault.save(&path, text.as_bytes(), Some(&fingerprint)) {
            Ok(SaveOutcome::Saved(new_fingerprint)) => {
                if let Some(open) = self.tab_mut().open.as_mut() {
                    open.fingerprint = new_fingerprint;
                }
                self.tab_mut().dirty = false;
                self.log.event("save", &format!("saved {name}"));
                if self.graph.is_some() {
                    self.refresh_graph(cx);
                }
                self.status = self.msgf("status.saved", &[("name", &name)]);
            }
            Ok(SaveOutcome::Conflict { .. }) => {
                self.log.event("save", &format!("conflict on {name}: nothing written"));
                self.status = self.msgf("status.conflict", &[("name", &name)]);
            }
            Err(e) => {
                self.log.event("error", &format!("saving {name}: {e:?}"));
                self.status = self.msgf("status.save_failed", &[("name", &name), ("reason", &format!("{e:?}"))]);
            }
        }
        cx.notify();
    }

    fn follow_wiki_link(&mut self, target: &str, cx: &mut Context<Self>) {
        let Some(vault) = self.vault.as_ref() else {
            return;
        };
        let from = self
            .open
            .as_ref()
            .map(|o| o.path.clone())
            .or_else(|| self.files.first().cloned());
        let Some(from) = from else {
            return;
        };
        let scanned = scan(&format!("[[{target}]]"));
        let resolved = scanned.links.first().map(|link| vault.resolve_link(&from, link));
        match resolved {
            Some(Resolution::Resolved(path)) => self.open_note(&path, cx),
            _ => {
                self.status = self.msgf("status.unresolved_link", &[("target", target)]);
                cx.notify();
            }
        }
    }

    fn click_file(&mut self, path: &str, cx: &mut Context<Self>) {
        if !path.ends_with(".md") {
            return;
        }
        if let Ok(vp) = VaultPath::new(path) {
            self.open_note(&vp, cx);
        }
    }

    fn click_folder(&mut self, folder: &str, cx: &mut Context<Self>) {
        let action = self.tree.click_folder(folder, &self.files);
        if let TreeAction::OpenFolderPage(page) = action {
            self.click_file(&page, cx);
        }
        cx.notify();
    }

    fn jump_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.editor().update(cx, |ed, cx| {
            ed.set_cursor(offset, cx);
            ed.focus(window, cx);
        });
        if let Some(top) = self.editor().read(cx).offset_screen_top(offset) {
            let scroll = self.scroll();
            let bounds = scroll.bounds();
            let current = scroll.offset();
            scroll.set_offset(point(current.x, current.y - (top - bounds.origin.y)));
        }
        cx.notify();
    }
}

impl Render for RootView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.perform_block_actions(window, cx);
        let p = self.palette;
        let (text, caret) = {
            let ed = self.editor().read(cx);
            (ed.text().to_string(), ed.cursor())
        };
        let outline = build_outline(&scan(&text).headings, text.len());
        let outline_rows = outline_rows(&outline, &self.collapsed, caret);
        let tree_rows = self.tree.rows(&self.files);
        let chevron_right = icon("chevron-right").map_or("", |i| i.glyph);
        let chevron_down = icon("chevron-down").map_or("", |i| i.glyph);
        let current_name = self
            .open
            .as_ref()
            .map(|o| o.path.file_name().to_string())
            .unwrap_or_default();
        let title = if self.is_dirty() {
            format!("{current_name} ({})", self.msg("title.unsaved"))
        } else {
            current_name
        };

        let sidebar = div()
            .id("sidebar")
            .w(px(260.))
            .h_full()
            .flex_none()
            .overflow_y_scroll()
            .border_r_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .flex()
            .flex_col()
            .child(div().px(px(10.)).py(px(8.)).text_color(rgb(p.muted)).child(self.msg("sidebar.files")))
            .children(tree_rows.into_iter().enumerate().map(|(i, row)| {
                let indent = px(8. + 14. * row.depth as f32);
                let path = row.path.clone();
                let line = div().id(("tree-row", i)).flex().flex_row().items_center().pl(indent).py(px(2.));
                match row.kind {
                    RowKind::Folder { expanded, .. } => {
                        let chev_path = path.clone();
                        let name_path = path.clone();
                        line.child(
                            div()
                                .id(("tree-chevron", i))
                                .w(px(16.))
                                .cursor_pointer()
                                .text_color(rgb(p.muted))
                                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    this.log.event("click", &format!("chevron {chev_path}"));
                                    this.tree.click_chevron(&chev_path);
                                    cx.notify();
                                }))
                                .child(if expanded { chevron_down } else { chevron_right }),
                        )
                        .child(
                            div()
                                .id(("tree-folder", i))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                    this.log.event("click", &format!("folder {name_path}"));
                                    this.click_folder(&name_path, cx);
                                }))
                                .child(row.name),
                        )
                    }
                    RowKind::File => line.child(div().w(px(16.))).child(
                        div()
                            .id(("tree-file", i))
                            .cursor_pointer()
                            .text_color(rgb(if path.ends_with(".md") { p.text } else { p.muted }))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                this.log.event("click", &format!("file {path}"));
                                this.click_file(&path, cx);
                            }))
                            .child(row.name),
                    ),
                }
            }));

        let scroll = self.scroll();
        let tab_bar = self.tab_bar(cx);
        let center = div()
            .id("note-scroll")
            .track_scroll(&scroll)
            .flex_1()
            .h_full()
            .overflow_y_scroll()
            .child(
                div()
                    .max_w(px(760.))
                    .mx_auto()
                    .px(px(24.))
                    .py(px(16.))
                    .text_size(px(16.))
                    .text_color(rgb(p.text))
                    .child(self.editor()),
            );

        let outline_panel = div()
            .id("outline")
            .w(px(240.))
            .h_full()
            .flex_none()
            .overflow_y_scroll()
            .border_l_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .flex()
            .flex_col()
            .child(div().px(px(10.)).py(px(8.)).text_color(rgb(p.muted)).child(self.msg("outline.title")))
            .children(if outline_rows.is_empty() {
                vec![div().px(px(10.)).text_color(rgb(p.muted)).child(self.msg("outline.empty")).into_any_element()]
            } else {
                outline_rows
                    .into_iter()
                    .enumerate()
                    .map(|(i, row)| {
                        let path = row.path.clone();
                        let offset = row.jump_to;
                        let marker = if !row.has_children {
                            ""
                        } else if row.collapsed {
                            chevron_right
                        } else {
                            chevron_down
                        };
                        div()
                            .id(("outline-row", i))
                            .flex()
                            .flex_row()
                            .pl(px(8. + 12. * row.depth as f32))
                            .py(px(2.))
                            .bg(rgb(if row.current { p.border } else { p.surface }))
                            .child(
                                div()
                                    .id(("outline-chevron", i))
                                    .w(px(16.))
                                    .cursor_pointer()
                                    .text_color(rgb(p.muted))
                                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                                        this.log.event("click", &format!("outline fold {path:?}"));
                                        toggle_collapsed(&mut this.collapsed, &path);
                                        cx.notify();
                                    }))
                                    .child(marker),
                            )
                            .child(
                                div()
                                    .id(("outline-text", i))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                        this.log.event("click", &format!("outline jump to {offset}"));
                                        this.jump_to(offset, window, cx);
                                    }))
                                    .child(row.text),
                            )
                            .into_any_element()
                    })
                    .collect()
            });

        let graph_open = self.graph.is_some();
        let graph_button = div()
            .id("graph-button")
            .px(px(10.))
            .py(px(2.))
            .mr(px(8.))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(if graph_open { p.border } else { p.surface }))
            .cursor_pointer()
            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                this.log.event("click", "graph button");
                if this.graph.is_some() {
                    this.close_graph();
                    cx.notify();
                } else {
                    this.open_graph(cx);
                }
            }))
            .child(self.msg("action.graph"));
        let middle = if self.pdf.is_some() {
            self.pdf_pane(window, cx)
        } else if self.graph.is_some() {
            self.graph_pane(cx)
        } else {
            div().flex_1().h_full().flex().flex_col().child(tab_bar).child(center).into_any_element()
        };
        div()
            .key_context("Root")
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let k = &ev.keystroke;
                let m = &k.modifiers;
                let shown = describe_key(&k.key, m.control, m.alt, m.platform, m.function, &k.unparse());
                this.log.event("key", &format!("{shown} held {}", ev.is_held));
                // A locked PDF takes the keys for its password field (REQ-PDF-1). The keys are not logged.
                if this.pdf_is_locked() && !(m.control || m.platform || m.alt) {
                    match k.key.as_str() {
                        "enter" => this.retry_pdf_password(cx),
                        "backspace" => {
                            if let Some(pane) = this.pdf.as_mut() {
                                pane.password.pop();
                            }
                            cx.notify();
                        }
                        _ => {
                            if let (Some(pane), Some(text)) = (this.pdf.as_mut(), k.key_char.as_ref()) {
                                pane.password.extend(text.chars().filter(|c| !c.is_control()));
                            }
                            cx.notify();
                        }
                    }
                    return;
                }
                if this.graph.is_some() && !(m.control || m.platform || m.alt) {
                    match k.key.as_str() {
                        "right" | "down" => this.graph_step(1, cx),
                        "left" | "up" => this.graph_step(-1, cx),
                        "escape" => {
                            if let Some(g) = this.graph.as_mut() {
                                g.focus = None;
                            }
                            cx.notify();
                        }
                        "enter" => {
                            let focus = this.graph.as_ref().and_then(|g| g.focus.clone());
                            if let Some(id) = focus {
                                this.open_graph_node(&id, window, cx);
                            }
                        }
                        _ => {}
                    }
                }
            }))
            .on_action(cx.listener(|this, _: &SaveNote, _window, cx| {
                this.log.event("action", "SaveNote");
                // A clean note is not written again: the same bytes would only touch its modification time (REQ-ED-3).
                if this.dirty {
                    this.save(cx);
                } else {
                    this.log.event("save", "nothing to save: the note has no changes");
                }
            }))
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.new_tab(window, cx)))
            .on_action(cx.listener(|this, _: &ReopenClosedTab, window, cx| this.reopen_closed_tab(window, cx)))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                if let Some(id) = this.tabs.active().map(|t| t.id) {
                    this.close_tab(id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CycleEditorMode, _window, cx| {
                this.cycle_editor_mode(cx);
            }))
            .on_action(cx.listener(|this, _: &CalloutCollapsed, _window, cx| {
                this.set_callout_default(true, cx);
            }))
            .on_action(cx.listener(|this, _: &CalloutOpen, _window, cx| {
                this.set_callout_default(false, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowLocalGraph, _window, cx| {
                this.log.event("action", "ShowLocalGraph");
                this.run_graph_command(cx);
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(p.background))
            .text_color(rgb(p.text))
            .child(
                div()
                    .px(px(12.))
                    .py(px(6.))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(div().flex_1().child(title)).child(graph_button)
                    .child(
                        div()
                            .id("save-button")
                            .px(px(10.))
                            .py(px(2.))
                            .border_1()
                            .border_color(rgb(p.border))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.log.event("click", "save button");
                                this.save(cx);
                            }))
                            .child(self.msg("action.save")),
                    ),
            )
            .child(div().flex_1().flex().flex_row().overflow_hidden().child(sidebar).child(middle).child(outline_panel))
            .child(
                div()
                    .px(px(12.))
                    .py(px(4.))
                    .border_t_1()
                    .border_color(rgb(p.border))
                    .text_color(rgb(p.muted))
                    .child(self.status.clone()),
            )
    }
}

/// Open the window and run until it closes.
pub fn run_window(options: LaunchOptions) {
    let dir = options.log_dir.clone().unwrap_or_else(default_log_dir);
    let log = match AppLog::open(&dir) {
        Ok(log) => Arc::new(log),
        Err(e) => {
            eprintln!("regolith: cannot write logs in {}: {e}", dir.display());
            return;
        }
    };
    eprintln!("regolith: log {}", log.path().display());
    install_panic_hook(log.clone());
    gpui_platform::application().run(move |cx: &mut App| {
        zorite_editor::bind_keys(cx);
        let key_log = log.clone();
        // Every keystroke that reaches the app, with the action it resolved to, or none.
        cx.observe_keystrokes(move |ev, _window, _cx| {
            let k = &ev.keystroke;
            let m = &k.modifiers;
            let shown = describe_key(&k.key, m.control, m.alt, m.platform, m.function, &k.unparse());
            let action = ev.action.as_ref().map_or("no action", |a| a.name());
            key_log.event("resolved", &format!("{shown} -> {action}"));
        })
        .detach();
        cx.bind_keys([KeyBinding::new("ctrl-alt-m", CycleEditorMode, None)]);
        cx.bind_keys([
            KeyBinding::new("ctrl-t", NewTab, None),
            KeyBinding::new("cmd-t", NewTab, None),
            KeyBinding::new("ctrl-w", CloseTab, None),
            KeyBinding::new("cmd-w", CloseTab, None),
            KeyBinding::new("ctrl-shift-t", ReopenClosedTab, None),
            KeyBinding::new("cmd-shift-t", ReopenClosedTab, None),
        ]);
        cx.bind_keys([KeyBinding::new("ctrl-alt-c", CalloutCollapsed, None), KeyBinding::new("ctrl-alt-o", CalloutOpen, None)]);
        cx.bind_keys([KeyBinding::new("ctrl-s", SaveNote, None), KeyBinding::new("cmd-s", SaveNote, None), KeyBinding::new("ctrl-alt-g", ShowLocalGraph, None), KeyBinding::new("cmd-alt-g", ShowLocalGraph, None)]);
        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |window, cx| cx.new(|cx| RootView::new(options, log, window, cx)),
        )
        .expect("the window opens");
        cx.activate(true);
    });
}

#[cfg(test)]
mod accessibility_tests {
    use super::*;

    /// REQ-QRY-14, REQ-BLK-13: a query list is a list, a query table is a table, a count is a status,
    /// a failed block is an alert and a picture is an image.
    #[test]
    fn req_qry_14_query_cards_take_list_and_table_roles() {
        assert_eq!(accessible_role("list"), Role::List);
        assert_eq!(accessible_role("table"), Role::Table);
        assert_eq!(accessible_role("status"), Role::Status);
        assert_eq!(accessible_role("alert"), Role::Alert);
        assert_eq!(accessible_role("img"), Role::Image);
    }
}
