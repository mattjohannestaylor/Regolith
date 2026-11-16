//! The window (D1, D2): file tree, note editor and outline, in GPUI with `regolith-markdown-editor-engine` as the
//! editing surface. Compiled only with the `window` feature, so tests and every other crate stay
//! headless. All decisions it draws are made by the headless models of this crate: `FileTreeState`
//! (REQ-FOLD-2), the outline (REQ-TOC-1), the catalog (REQ-SET-3) and the icons (REQ-VIS-4).
//!
//! Written against the GPUI snapshot `gpui-pre =0.3.9` and `regolith-markdown-editor-engine 0.11` from their published
//! API notes, not compiled. Expect small API mismatches on the first build.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::AnyView;
use gpui::RenderImage;
use gpui::{
    AnyElement, App, Bounds, ClickEvent, Context, Div, Entity, FocusHandle, IntoElement,
    KeyBinding, KeyDownEvent, MouseMoveEvent, ParentElement, PathBuilder, PathPromptOptions,
    Render, Role, ScrollHandle, SharedString, Styled, Window, WindowBounds, WindowOptions, actions,
    canvas, div, point, prelude::*, px, rgb, size,
};
use std::sync::atomic::{AtomicUsize, Ordering};

use regolith_markdown_app_model::{
    Catalog, Registry, Surface, Theme, ThemeKind, builtin_themes, format_message, lookup,
    new_registry,
};
use regolith_markdown_blocks::DEFAULT_BLOCK_TIMEOUT;
use regolith_markdown_editor_engine::{EditorEvent, EditorState};
use regolith_markdown_editor_ui::{EditorPalette, syntax_style};
use regolith_markdown_syntax::scan;
use regolith_markdown_vault_core::{FileKind, RenamePlan, Resolution, VaultPath};

use crate::applog::{
    AppLog, default_log_dir, describe_key, install_panic_hook, user_settings_path,
};
use crate::blockviews::{
    BlockColors, BlockViews, CardAction, CardState, column_widths, drawn_blocks_in, header_cells,
    join_cells, picture_box, saved_views_from, toggle_task_bytes,
};
use crate::catalog::english_catalog;
use crate::clock::SystemClock;
use crate::filetree::{FileTreeState, RowKind, TreeAction};
use crate::foldstore;
use crate::graphfilter;
use crate::graphnav::{self, ClickAction, Viewport};
use crate::graphview::{self, LinkTo, NoteEntry};
use crate::icons::icon;
use crate::outline::{build_outline, outline_rows, toggle_collapsed};
use crate::panes::{self, Panes};
use crate::pdfview::{PAGE_GAP, PdfFailure, PdfView, dark_invert};
use crate::shell::{list_view, radius};
use crate::sync::{self, CrMap};
use crate::tabs::{TabId, TabList};
use gpui::{
    Image, ImageFormat, MouseButton, MouseDownEvent, MouseUpEvent, ObjectFit, ScrollWheelEvent, img,
};
use regolith_markdown_blocks::TocEntry;
use regolith_markdown_blocks::query::{Clock, RowTarget};
use regolith_markdown_editor_core::{Selection, Version};
use regolith_markdown_graph::{
    CancelToken, Direction, GraphData, LARGE_GRAPH_NODES, LargeGraphNotice, LayoutOptions,
    NodeKind, Point, Positions, new_layout, positions_from_text, positions_to_text,
};
use regolith_markdown_pdf_core::{FitMode, HayroBackend, PageImage};
use regolith_markdown_tasks::{IndexedTask, Weekday};
use regolith_markdown_workspace::CalloutFold;
use regolith_markdown_workspace::{
    ConflictChoice, DocumentId, EventSeq, Geometry, LaunchRequest, OpenedWindow, PrimaryInstance,
    SaveResult, Session, SessionEvent, SessionId, SessionOptions, SplitDirection, TabLayout,
    UnsavedChoice, VaultLayout, ViewId, WindowId, WindowLayout, Workspace, WorkspaceError,
    WorkspaceOptions, new_workspace,
};

actions!(
    regolith,
    [
        SaveNote,
        ShowLocalGraph,
        CycleEditorMode,
        ToggleTheme,
        CalloutCollapsed,
        CalloutOpen,
        NewTab,
        CloseTab,
        ReopenClosedTab,
        SplitRight,
        SplitDown,
        SwitchPane,
        CloseSplit,
        NewWindow,
        MoveTabToNewWindow,
        MoveTabToNextWindow,
        RenameNote,
        OpenVaultHere,
        OpenVaultNewWindow
    ]
);

/// The width of the file tree and the outline together, and the height of the bars above a split: what the centre
/// column gives up, used to turn a divider drag in pixels into a share of the column (REQ-WIN-5). Approximate: the
/// divider follows the pointer to within a few percent.
const SIDE_PANELS_PX: f32 = 520.0;
/// The height of the tab bar, and how far past it (or past the window's edge) a dragged tab must go to leave the
/// window (REQ-WIN-5).
const TAB_BAR_PX: f32 = 36.0;
const TEAR_OFF_PX: f32 = 100.0;
const SPLIT_CHROME_PX: f32 = 120.0;

/// How long the keyboard must rest before an edited note is written (D60). Autosave is on by default; a
/// setting for it comes with the settings screen.
const AUTOSAVE_MS: u64 = 2000;

/// What the window needs to start.
#[derive(Clone)]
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
    /// The window's text color, `0xRRGGBB`: a card's text is drawn in it whatever the text style around it says.
    ink: u32,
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
            .p_2()
            // The card is as tall as the editor reserved for it (D109); what does not fit is cut, not drawn over the
            // text that follows.
            .h(px(self.state.height))
            .text_color(rgb(self.ink))
            .overflow_hidden();
        // A picture is drawn as an image (SVG, 6.18.9); the text alternative stays for screen readers.
        match &self.state.picture {
            Some(svg) => {
                let picture = img(Arc::new(Image::from_bytes(
                    ImageFormat::Svg,
                    svg.clone().into_bytes(),
                )))
                .w_full()
                .h(px(picture_box(&self.state)))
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
        // The columns of a table line up: each is as wide as its longest cell.
        let widths = if is_table {
            column_widths(&self.state.columns, &self.state.rows)
        } else {
            Vec::new()
        };
        let column = |i: usize| px(widths.get(i).copied().unwrap_or(80.0));
        if is_table && !self.state.columns.is_empty() {
            serial += 1;
            let mut header = div()
                .id((self.id.clone(), serial))
                .role(Role::Row)
                .flex()
                .flex_row()
                .gap_2();
            for (i, name) in self.state.columns.iter().enumerate() {
                serial += 1;
                header = header.child(
                    div()
                        .id((self.id.clone(), serial))
                        .role(Role::ColumnHeader)
                        .flex_none()
                        .w(column(i))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .child(name.clone()),
                );
            }
            card = card.child(header);
        } else if !self.state.columns.is_empty() {
            card = card.child(join_cells(&header_cells(
                &self.state.columns,
                &self.state.rows,
            )));
        }
        // The state holds only the rows that fit, and a last row saying how many were left out.
        for row in &self.state.rows {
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
                        .on_mouse_down(MouseButton::Left, move |_, _, _| {
                            queue.borrow_mut().push(action.clone())
                        }),
                );
            }
            let mut text = if is_table && row.cells.len() > 1 {
                // A table row: one cell per column, each a cell of the row for assistive technology.
                let mut cells = div().flex().flex_row().gap_2();
                for (i, cell) in row.cells.iter().enumerate() {
                    serial += 1;
                    cells = cells.child(
                        div()
                            .id((self.id.clone(), serial))
                            .role(Role::Cell)
                            .flex_none()
                            .w(column(i))
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .child(cell.clone()),
                    );
                }
                cells
            } else {
                div().child(join_cells(&row.cells))
            };
            if let Some(action) = &row.open {
                let queue = Rc::clone(&self.actions);
                let action = action.clone();
                text = text.on_mouse_down(MouseButton::Left, move |_, _, _| {
                    queue.borrow_mut().push(action.clone())
                });
            }
            card = card.child(line.child(text));
        }
        card
    }
}

/// The workspace of this process, shared by every window (D99, D101). The UI is one thread, so a `RefCell` is enough;
/// no borrow is ever held across a call that can reach it again (`with_session` takes a closure for that reason).
pub type SharedWorkspace = Rc<RefCell<Box<dyn Workspace>>>;

/// The process's open windows by their workspace id, to focus one, hand it a tab, or open a note in it (REQ-WIN-4,
/// REQ-WIN-5).
type WindowRegistry =
    Rc<RefCell<std::collections::HashMap<WindowId, gpui::WindowHandle<RootView>>>>;

/// The current layout of every window of the process, with the session each belongs to, so a vault's layout file
/// holds only its own windows (REQ-WIN-6, REQ-WIN-7).
type LayoutMap = Rc<RefCell<std::collections::BTreeMap<WindowId, (SessionId, WindowLayout)>>>;

/// Milliseconds since the process started: the clock the session's focus and snapshot timers use.
fn now_ms() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// A window's place and size, for the layout file (REQ-WIN-6).
fn geometry_of(window: &Window) -> Geometry {
    let (b, maximized) = match window.window_bounds() {
        WindowBounds::Windowed(b) => (b, false),
        WindowBounds::Maximized(b) | WindowBounds::Fullscreen(b) => (b, true),
    };
    Geometry {
        x: f32::from(b.origin.x) as i32,
        y: f32::from(b.origin.y) as i32,
        width: f32::from(b.size.width).max(0.0) as u32,
        height: f32::from(b.size.height).max(0.0) as u32,
        maximized,
    }
}

/// What a window is given by the process to start: the shared workspace and the result of opening its vault in it.
struct Shared {
    ws: SharedWorkspace,
    opened: Result<OpenedWindow, WorkspaceError>,
    /// The layout saved for this window, to restore (AC-WIN-5).
    restore: Option<WindowLayout>,
    /// The current layout of every window of the process, so one save writes them all (REQ-ED-13).
    layouts: LayoutMap,
    /// The process's windows (shared).
    windows: WindowRegistry,
}

/// The second pane of a split (REQ-WIN-5, D99). The window's `tabs` always hold the focused pane, so everything that
/// works on the active tab works on the focused pane; focusing the other pane swaps the two lists.
/// A divider drag in progress: the first pane's share and the pointer position (along the split) when it began.
#[derive(Clone, Copy)]
struct DividerDrag {
    start_ratio: f32,
    start_pos: f32,
}

/// The rename command's state (REQ-VLT-7, REQ-WIN-8): the path being typed, and the plan once it was shown.
struct RenameState {
    from: VaultPath,
    text: String,
    plan: Option<RenamePlan>,
    error: Option<String>,
}

struct OtherPane {
    tabs: TabList<NoteTab>,
    direction: SplitDirection,
    /// The first (left or top) pane's share of the column.
    ratio: f32,
    /// `RootView::tabs` currently holds the second (right or bottom) pane.
    focused_is_second: bool,
}

/// The note a tab shows: its document in the session, this tab's view of it, and what the sync layer needs to keep
/// the editor's text and the document's text in step (REQ-WIN-1, REQ-WIN-2, D101).
struct OpenNote {
    path: VaultPath,
    doc: DocumentId,
    view: ViewId,
    /// Offsets of the document's text against the editor's text (identity unless the file has CRLF breaks).
    map: CrMap,
    /// The document version the editor's text is at; a newer one means the editor must load the text again.
    version: Version,
}

/// One tab: its note, its editor (with its own undo history and caret), whether its text has unsaved changes, and
/// its scroll position (REQ-WIN-2, BV-2).
struct NoteTab {
    open: Option<OpenNote>,
    editor: Entity<EditorState>,
    scroll: ScrollHandle,
    /// The PDF in this tab's pane, while another tab is active (REQ-WIN-5; the active tab's is `RootView::pdf`).
    pdf: Option<PdfPane>,
    /// This tab's folded outline entries, while another tab is active (the active tab's is `RootView::collapsed`).
    collapsed: BTreeSet<Vec<usize>>,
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
    Pan {
        last: (f32, f32),
        moved: bool,
    },
    Node {
        id: String,
        last: (f32, f32),
        moved: bool,
    },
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
    let previous = if previous.is_empty() {
        None
    } else {
        Some(previous)
    };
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
    let paths = [
        Some(root.join(".regolith").join("settings.toml")),
        user_settings_path(),
    ];
    for path in paths.into_iter().flatten() {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        match regolith_markdown_app_model::parse_settings(&text) {
            Ok(doc) => layers.push(doc),
            Err(e) => log.event(
                "settings",
                &format!("{} was not read: {e:?}", path.display()),
            ),
        }
    }
    layers.push(regolith_markdown_app_model::default_settings());
    let refs: Vec<&dyn regolith_markdown_app_model::SettingsDoc> =
        layers.iter().map(|l| l.as_ref()).collect();
    let timeout = regolith_markdown_app_model::block_timeout_ms(&refs)
        .map_or(DEFAULT_BLOCK_TIMEOUT, Duration::from_millis);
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
        self.editor()
            .update(cx, |ed, cx| ed.set_caret_callout_default(collapsed, cx));
        self.log.event(
            "callout",
            if collapsed {
                "default collapsed"
            } else {
                "default open"
            },
        );
        cx.notify();
    }

    /// Moves to the next editing mode: live preview, source, reading, live preview (REQ-ED-1, D91).
    /// Switches between the light and the dark theme while the window is open (REQ-SET-2, `ctrl-alt-t`). The window's
    /// chrome, the editor styling of every open tab, the colors blocks are drawn in and the inversion of PDF pages
    /// change together. The note's text is not touched.
    fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        self.apply_theme(!self.dark, cx);
    }

    fn apply_theme(&mut self, dark: bool, cx: &mut Context<Self>) {
        use regolith_markdown_editor_core::EditorMode;
        let wanted = if dark {
            ThemeKind::Dark
        } else {
            ThemeKind::Light
        };
        let themes = builtin_themes();
        let Some(theme) = themes.iter().find(|t| t.kind == wanted).cloned() else {
            return;
        };
        let palette = palette_of(&theme);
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
        let theme_id = if dark { "dark" } else { "light" };
        self.dark = dark;
        self.palette = palette;
        self.markdown_style = style.clone();
        self.blocks.borrow_mut().set_theme(
            theme_id,
            BlockColors::from_rgb(
                theme_id,
                palette.background,
                palette.text,
                palette.muted,
                palette.border,
            ),
        );
        // The card views are made again with the cards; the editor reads them on its next layout.
        self.block_views.borrow_mut().clear();
        self.cards.clear();
        // Source mode shows no styling (apply_editor_mode), so a switch keeps it off there.
        let styled = self.editor_mode != EditorMode::Source;
        for tab in self.tabs.tabs() {
            let style = style.clone();
            tab.payload.editor.update(cx, |ed, cx| {
                if styled {
                    ed.set_markdown_style(style, cx);
                }
            });
        }
        self.log.event("theme", theme_id);
        // The choice is kept for the next start (D112). A failure is logged and does not stop the switch.
        if let Err(reason) = crate::themepref::save_theme_choice(dark) {
            self.log
                .event("settings", &format!("the theme was not saved: {reason}"));
        }
        cx.notify();
    }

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
    fn apply_editor_mode(
        &mut self,
        mode: regolith_markdown_editor_core::EditorMode,
        cx: &mut Context<Self>,
    ) {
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
            g.viewport.zoom_at(
                factor,
                MAP_WIDTH / 2.0,
                MAP_HEIGHT / 2.0,
                MAP_WIDTH,
                MAP_HEIGHT,
            );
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
    let options = regolith_markdown_vcs::VcsOptions {
        device: "window".to_string(),
        git_binary: None,
    };
    match regolith_markdown_vcs::detect(root, &options) {
        Ok(Some(mut repo)) => {
            if let Err(e) = repo.ensure_excluded(&["**/.regolith/state.toml"]) {
                log.event(
                    "error",
                    &format!("could not exclude state.toml from git: {e:?}"),
                );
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
    let mut pixels = if dark {
        dark_invert(&page.rgba)
    } else {
        page.rgba.clone()
    };
    for px in pixels.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    let buffer = image::RgbaImage::from_raw(page.width, page.height, pixels)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

struct RootView {
    /// The process's workspace, shared with every other window (D99).
    ws: SharedWorkspace,
    /// This window and its vault session in the workspace. `None` when the vault did not open.
    window_id: Option<WindowId>,
    session_id: Option<SessionId>,
    /// The last session event this window has seen (REQ-WIN-8).
    event_cursor: EventSeq,
    /// The unfocused pane, when the centre column is split (REQ-WIN-5).
    other: Option<OtherPane>,
    divider_drag: Option<DividerDrag>,
    /// The tab whose title the pointer went down on; released far from the bar, it becomes a window (REQ-WIN-5).
    tab_drag: Option<crate::tabs::TabId>,
    rename: Option<RenameState>,
    /// A saved layout is being restored: tab changes do not write the layout until it is whole.
    restoring: bool,
    /// How this window was launched, to open more windows like it (REQ-WIN-6).
    launch: LaunchOptions,
    /// The process's windows, and this window's place and size (REQ-WIN-4, REQ-WIN-6).
    windows: WindowRegistry,
    geometry: Option<Geometry>,
    /// The layout of every window of the process (shared), and the one last written for this window.
    layouts: LayoutMap,
    last_layout: Option<WindowLayout>,
    /// The views of closed tabs, oldest first, kept attached so a reopened tab keeps its undo history (BV-2).
    closed_views: Vec<ViewId>,
    /// The vault's folder. `.regolith/state.toml` (REQ-ED-13) is kept beneath it.
    vault_root: PathBuf,
    /// The PDF in the pane, when one is open (REQ-PDF-1).
    pdf: Option<PdfPane>,
    /// The window is dark: PDF pages are inverted (REQ-PDF-1).
    dark: bool,
    /// When the session was last asked to bring its index up to date for an open graph (REQ-GRPH-4).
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
    markdown_style: regolith_markdown_editor_engine::SyntaxStyle,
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
    /// The saved task views read from the session (REQ-TASK-5), and the stamp of the files they came from.
    saved_views: Vec<regolith_markdown_tasks::View>,
    saved_views_stamp: Option<u64>,
    /// When the view files were last read, in milliseconds. They are read at most once a second.
    saved_views_checked: Option<u64>,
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
        self.tabs
            .active()
            .map(|t| &t.payload)
            .expect("the window always has an active tab")
    }

    fn tab_mut(&mut self) -> &mut NoteTab {
        self.tabs
            .active_mut()
            .expect("the window always has an active tab")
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

    /// Whether the active tab's document has unsaved changes. The session keeps this (REQ-WIN-1), not the window.
    fn is_dirty(&self) -> bool {
        self.tab_dirty(self.tab())
    }

    fn tab_dirty(&self, tab: &NoteTab) -> bool {
        tab.open
            .as_ref()
            .and_then(|o| self.with_session(|s| s.document(o.doc).map(|d| d.dirty)))
            .flatten()
            .unwrap_or(false)
    }

    /// Run `f` on this window's session; `None` when the vault did not open. The workspace is borrowed only for the
    /// call, so `f` must not reach the workspace again.
    fn with_session<R>(&self, f: impl FnOnce(&mut dyn Session) -> R) -> Option<R> {
        let id = self.session_id?;
        let mut ws = self.ws.borrow_mut();
        ws.session_mut(id).map(f)
    }

    /// The open tab that shows `view`. Tabs closed for reopening are not reachable here; they are loaded again when
    /// reopened (`reopen_closed_tab`).
    fn slot_mut(&mut self, view: ViewId) -> Option<&mut NoteTab> {
        let shows = |p: &NoteTab| p.open.as_ref().is_some_and(|o| o.view == view);
        if self.tabs.tabs().iter().any(|t| shows(&t.payload)) {
            self.tabs
                .tabs_mut()
                .iter_mut()
                .map(|t| &mut t.payload)
                .find(|p| shows(p))
        } else {
            self.other.as_mut().and_then(|o| {
                o.tabs
                    .tabs_mut()
                    .iter_mut()
                    .map(|t| &mut t.payload)
                    .find(|p| shows(p))
            })
        }
    }

    /// Every open tab of the window, the focused pane's first.
    fn all_tabs(&self) -> impl Iterator<Item = &NoteTab> {
        self.tabs.tabs().iter().map(|t| &t.payload).chain(
            self.other
                .iter()
                .flat_map(|o| o.tabs.tabs().iter().map(|t| &t.payload)),
        )
    }

    /// The note shown by the tab whose editor is `editor`, in either pane.
    fn open_of_editor(&self, editor: &Entity<EditorState>) -> Option<&OpenNote> {
        self.all_tabs()
            .find(|t| t.editor == *editor)
            .and_then(|t| t.open.as_ref())
    }

    /// Load the document's text into the tab's editor again, with its selection (D101). Used when a delta cannot be
    /// shown (a line break would be cut), when the document changed from outside (reload, merge) and when a closed
    /// tab is reopened.
    fn reload_view(&mut self, view: ViewId, cx: &mut Context<Self>) {
        let loaded = self
            .with_session(|s| {
                let doc = s.document_of(view)?;
                let text = s.editor(doc)?.text();
                let version = s.document(doc)?.version;
                Some((text, version, s.view_selections(view)))
            })
            .flatten();
        let Some((text, version, selections)) = loaded else {
            return;
        };
        let map = CrMap::from_session_text(&text);
        let editor_text = sync::editor_text(&text);
        let selection = selections.first().map(|sel| map.selection_to_editor(sel));
        let Some(tab) = self.slot_mut(view) else {
            return;
        };
        if let Some(open) = tab.open.as_mut() {
            open.map = map;
            open.version = version;
        }
        let editor = tab.editor.clone();
        editor.update(cx, |ed, cx| {
            ed.set_text(editor_text, cx);
            if let Some((anchor, head)) = selection {
                ed.set_selection(anchor, head, cx);
            }
        });
        self.log
            .event("sync", "the editor loaded the document's text again");
        cx.notify();
    }

    /// Give the session what the user did in `source` since the last call: the editor's queued edits become one
    /// transaction on this tab's view (REQ-WIN-2, REQ-ED-11). Returns false when the tab has no document (an empty
    /// tab) or the edits could not be applied, in which case the editor loads the document's text again.
    fn push_editor_edits(&mut self, source: &Entity<EditorState>, cx: &mut Context<Self>) -> bool {
        if !self.all_tabs().any(|t| t.editor == *source) {
            return false;
        }
        let (edits, selection, keystroke) = source.update(cx, |ed, _| {
            (
                ed.take_edits(),
                ed.selection(),
                ed.last_edit_was_keystroke(),
            )
        });
        if edits.is_empty() {
            return true;
        }
        let Some((view, doc, map)) = self
            .open_of_editor(source)
            .map(|o| (o.view, o.doc, o.map.clone()))
        else {
            return false;
        };
        let before = self
            .with_session(|s| s.view_selections(view))
            .unwrap_or_default();
        let tx = match sync::edits_to_transaction(&edits, &map, before, selection, keystroke) {
            Ok(tx) => tx,
            Err(e) => {
                self.log.event(
                    "error",
                    &format!("edits did not become a transaction: {e:?}"),
                );
                self.reload_view(view, cx);
                return false;
            }
        };
        let rebuild = sync::map_needs_rebuild(&map, &tx);
        let applied = match self.with_session(|s| s.apply(view, tx)) {
            Some(Ok(applied)) => applied,
            other => {
                self.log.event(
                    "error",
                    &format!(
                        "the session refused an edit: {:?}",
                        other.map(|r| r.map(|_| ()))
                    ),
                );
                self.reload_view(view, cx);
                return false;
            }
        };
        let others = self.with_session(|s| s.views_of(doc).len()).unwrap_or(1) > 1;
        if rebuild || others {
            self.show_applied(doc, &applied, Some(view), cx);
        } else if let Some(open) = self.slot_mut(view).and_then(|t| t.open.as_mut()) {
            // The common case: one view, no CRLF. Nothing to read back, so no copy of the text is made.
            open.version = applied.new_version;
        }
        true
    }

    /// Show what the session applied to a document in every one of this window's views of it, except `skip` (the view
    /// that made the edit, whose editor already has it). The text changes through `apply_external_edit`, so no
    /// editor records it as its own edit; each view's selection then comes from the session, which mapped it
    /// (REQ-WIN-2). A change that cannot be expressed as edits loads the text again instead.
    fn show_applied(
        &mut self,
        doc: DocumentId,
        applied: &regolith_markdown_editor_core::Applied,
        skip: Option<ViewId>,
        cx: &mut Context<Self>,
    ) {
        let views = self.with_session(|s| s.views_of(doc)).unwrap_or_default();
        let Some(text) = self
            .with_session(|s| s.editor(doc).map(|e| e.text()))
            .flatten()
        else {
            return;
        };
        let has_cr = text.contains('\r');
        for view in views {
            let Some(old_map) = self
                .slot_mut(view)
                .and_then(|t| t.open.as_ref().map(|o| o.map.clone()))
            else {
                continue;
            };
            let new_map = if old_map.is_identity() && !has_cr {
                old_map.clone()
            } else {
                CrMap::from_session_text(&text)
            };
            let edits = if skip == Some(view) {
                Ok(Vec::new())
            } else {
                sync::applied_to_editor_edits(applied, &old_map, &text)
            };
            let selection = self
                .with_session(|s| s.view_selections(view))
                .and_then(|v| v.first().cloned())
                .map(|sel| new_map.selection_to_editor(&sel));
            let Some(tab) = self.slot_mut(view) else {
                continue;
            };
            if let Some(open) = tab.open.as_mut() {
                open.map = new_map;
                open.version = applied.new_version;
            }
            let editor = tab.editor.clone();
            match edits {
                Ok(edits) => {
                    if skip != Some(view) {
                        editor.update(cx, |ed, cx| {
                            for (range, replacement) in &edits {
                                ed.apply_external_edit(range.clone(), replacement, cx);
                            }
                            if let Some((anchor, head)) = selection {
                                ed.set_selection(anchor, head, cx);
                            }
                        });
                    }
                }
                Err(e) => {
                    self.log.event(
                        "sync",
                        &format!("a delta could not be shown ({e:?}); loading the text again"),
                    );
                    self.reload_view(view, cx);
                }
            }
        }
        cx.notify();
    }

    /// The editor asked for an undo or a redo; the document's history is in the session (REQ-WIN-2: undo is per
    /// document, so an edit made in another tab of the same note is undone first when it was the last).
    fn host_undo_redo(&mut self, source: &Entity<EditorState>, redo: bool, cx: &mut Context<Self>) {
        self.push_editor_edits(source, cx);
        let Some((view, doc)) = self.open_of_editor(source).map(|o| (o.view, o.doc)) else {
            return;
        };
        let result = self.with_session(|s| if redo { s.redo(view) } else { s.undo(view) });
        match result {
            Some(Ok(Some(applied))) => {
                self.show_applied(doc, &applied, None, cx);
                self.refresh_outline(cx);
                self.schedule_autosave(cx);
            }
            Some(Ok(None)) => {}
            other => self.log.event(
                "error",
                &format!("undo or redo failed: {:?}", other.map(|r| r.map(|_| ()))),
            ),
        }
        cx.notify();
    }

    /// Keep the session's selection of this tab's view current, so `selection_before` of the next edit and the layout
    /// file are right (REQ-WIN-2, REQ-ED-13). Pending edits go first, so the session's text is what the selection
    /// is measured against.
    fn store_selection(&mut self, source: &Entity<EditorState>, cx: &mut Context<Self>) {
        if !self.push_editor_edits(source, cx) {
            return;
        }
        let (anchor, head) = source.read(cx).selection();
        let Some((view, selection)) = self
            .open_of_editor(source)
            .map(|o| (o.view, o.map.selection_to_session(anchor, head)))
        else {
            return;
        };
        self.with_session(|s| s.set_view_selections(view, vec![selection]));
    }

    /// The vault's files from the session (REQ-WIN-1: the window holds no vault of its own).
    fn refresh_files(&mut self) {
        let files = self.with_session(|s| {
            s.list_files()
                .map(|entries| {
                    entries
                        .into_iter()
                        .filter(|e| e.kind != FileKind::Folder)
                        .map(|e| e.path)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        });
        if let Some(files) = files {
            self.files = files;
        }
    }

    /// Bring the session up to date with the folder and show what changed from outside or in another window: a clean
    /// document reloaded, a dirty one merged or put in conflict (REQ-VLT-5, REQ-WIN-8). Runs on the UI tick.
    fn pump_session(&mut self, cx: &mut Context<Self>) {
        let cursor = self.event_cursor;
        let Some(events) = self.with_session(|s| {
            // Snapshots whose time has come (REQ-WIN-9: per vault, not per window); errors are the session's to log.
            let _ = s.run_due_snapshots(now_ms());
            s.pump();
            s.events_after(cursor)
        }) else {
            return;
        };
        let Some((last, _)) = events.last() else {
            return;
        };
        self.event_cursor = *last;
        let mut files_changed = false;
        let mut docs: BTreeSet<DocumentId> = BTreeSet::new();
        let mut conflicted: Option<DocumentId> = None;
        for (_, event) in &events {
            match event {
                SessionEvent::FileChanged(_) => files_changed = true,
                SessionEvent::DocumentReloaded(d) | SessionEvent::DocumentMerged(d) => {
                    docs.insert(*d);
                }
                SessionEvent::DocumentConflict(d) => conflicted = Some(*d),
                _ => {}
            }
        }
        // A view whose document is at a version other than the one its editor shows is loaded again; the views that
        // made the edit are already at the current version, so their own edits cause nothing here.
        let mut stale: Vec<ViewId> = Vec::new();
        for tab in self.all_tabs() {
            let Some(open) = tab.open.as_ref() else {
                continue;
            };
            let current = self
                .with_session(|s| s.document(open.doc).map(|d| d.version))
                .flatten();
            if docs.contains(&open.doc) || current.is_some_and(|v| v != open.version) {
                stale.push(open.view);
            }
        }
        for view in stale {
            self.reload_view(view, cx);
        }
        if files_changed {
            self.refresh_files();
        }
        self.sync_tab_paths();
        if let Some(doc) = conflicted {
            let name = self
                .with_session(|s| s.document(doc).map(|d| d.path.file_name().to_string()))
                .flatten()
                .unwrap_or_default();
            self.status = self.msgf("status.conflict", &[("name", &name)]);
        }
        cx.notify();
    }

    /// A new editor for a tab, set up as the other tabs are: the markdown style, the current editing mode, the block
    /// provider and the handlers for its events (REQ-ED-1, REQ-BLK-3).
    fn new_tab_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorState> {
        use regolith_markdown_editor_core::EditorMode;
        let placeholder = self.placeholder.clone();
        let editor = cx.new(|cx| EditorState::new(window, cx).with_placeholder(placeholder));
        let (mode, style) = (self.editor_mode, self.markdown_style.clone());
        editor.update(cx, |ed, cx| {
            // The session owns the text, the undo history and the dirty state (D101): the editor reports its edits,
            // asks the host to undo and redo, and never rewrites a byte the user did not type (ZG1).
            ed.set_host_history(true);
            ed.set_normalize_math_on_edit(false);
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
                let id =
                    queue
                        .borrow_mut()
                        .request(kind, source, f32::from(width).max(1.0) as u32)?;
                let views = views.borrow();
                views.get(&id).map(|(v, h)| (v.clone(), px(*h)))
            });
        });
        cx.subscribe(
            &editor,
            |this: &mut RootView, source, event: &EditorEvent, cx| {
                this.log.event("editor", event_name(event));
                match event {
                    EditorEvent::Changed => {
                        this.push_editor_edits(&source, cx);
                        this.refresh_outline(cx);
                        this.schedule_autosave(cx);
                        cx.notify();
                    }
                    EditorEvent::SelectionChanged => {
                        this.store_selection(&source, cx);
                        cx.notify();
                    }
                    EditorEvent::UndoRequested => this.host_undo_redo(&source, false, cx),
                    EditorEvent::RedoRequested => this.host_undo_redo(&source, true, cx),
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
            },
        )
        .detach();
        editor
    }

    /// Adds a tab with an empty note and makes it the active one.
    fn add_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> TabId {
        let editor = self.new_tab_editor(window, cx);
        let id = self.tabs.open(NoteTab {
            open: None,
            editor,
            scroll: ScrollHandle::new(),
            pdf: None,
            collapsed: BTreeSet::new(),
        });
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
            let name = self
                .open_ref()
                .map(|o| o.path.file_name().to_string())
                .unwrap_or_default();
            self.status = self.msgf("status.unsaved_kept", &[("name", &name)]);
            cx.notify();
            return false;
        }
        true
    }

    /// What changes with the active tab: the PDF pane closes, the outline and folds follow the note, and the editor
    /// takes the keyboard.
    fn after_tab_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The pane and the folded outline belong to the tab: the tab being shown brings its own back (REQ-WIN-5).
        let tab = self.tab_mut();
        let (pdf, collapsed) = (tab.pdf.take(), std::mem::take(&mut tab.collapsed));
        self.pdf = pdf;
        self.collapsed = collapsed;
        self.refresh_outline(cx);
        self.follow_active_note(cx);
        self.editor().update(cx, |ed, cx| ed.focus(window, cx));
        if !self.restoring {
            self.save_layout(false);
        }
        cx.notify();
    }

    /// Put the active tab's PDF pane and folded outline back on the tab, before another tab is shown.
    fn stash_active_tab(&mut self) {
        let (pdf, collapsed) = (self.pdf.take(), std::mem::take(&mut self.collapsed));
        let tab = self.tab_mut();
        tab.pdf = pdf;
        tab.collapsed = collapsed;
    }

    /// Makes another tab active (REQ-WIN-5). The current tab is saved first.
    fn switch_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.active().map(|t| t.id) == Some(id) {
            return;
        }
        if !self.leave_active_tab(cx) {
            return;
        }
        self.stash_active_tab();
        if self.tabs.activate(id) {
            self.after_tab_change(window, cx);
        }
    }

    /// Opens a new tab with an empty note (REQ-WIN-5).
    fn new_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.leave_active_tab(cx) {
            return;
        }
        self.stash_active_tab();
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
        if is_active {
            self.stash_active_tab();
        } else if !self.save_tab(id, cx) {
            return;
        }
        // The view stays attached while the tab can be reopened, so the document keeps its undo history (BV-2).
        let view = self
            .tabs
            .get(id)
            .and_then(|t| t.open.as_ref().map(|o| o.view));
        // The blocks the closed note draws, read before it goes. Their cards are dropped below unless an open note
        // still draws them (REQ-BLK-3).
        let closed_blocks = self
            .tabs
            .get(id)
            .and_then(|t| t.open.as_ref().map(|o| o.doc))
            .map(|doc| self.drawn_blocks_of(doc))
            .unwrap_or_default();
        if !self.tabs.close(id) {
            return;
        }
        let kept_blocks: HashSet<(String, String)> = self
            .tabs
            .tabs()
            .iter()
            .filter_map(|t| t.payload.open.as_ref().map(|o| o.doc))
            .flat_map(|doc| self.drawn_blocks_of(doc))
            .collect();
        if self
            .blocks
            .borrow_mut()
            .drop_unused(&closed_blocks, &kept_blocks)
            > 0
        {
            self.log.event("blocks", "cards of a closed note dropped");
        }
        if let Some(view) = view {
            self.closed_views.push(view);
            if self.closed_views.len() > crate::tabs::REOPEN_LIMIT {
                let oldest = self.closed_views.remove(0);
                self.release_view(oldest);
            }
        }
        self.log.event("tab", "closed");
        if self.tabs.is_empty() {
            self.add_tab(window, cx);
        } else if is_active {
            self.after_tab_change(window, cx);
        }
        cx.notify();
    }

    /// The blocks a document draws now, as keys for [`BlockViews::drop_unused`] (REQ-BLK-3).
    fn drawn_blocks_of(&self, doc: DocumentId) -> HashSet<(String, String)> {
        self.with_session(|s| s.editor(doc).map(|e| drawn_blocks_in(&e.text())))
            .flatten()
            .unwrap_or_default()
    }

    /// Reopens the most recently closed tab, with its text, caret and undo history (BV-2).
    fn reopen_closed_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.leave_active_tab(cx) {
            return;
        }
        self.stash_active_tab();
        if self.tabs.reopen_closed().is_some() {
            // Its editor missed every edit made while it was closed; the document has them all.
            if let Some(view) = self.tab().open.as_ref().map(|o| o.view) {
                self.closed_views.retain(|v| *v != view);
                self.reload_view(view, cx);
            }
            self.log.event("tab", "reopened");
            self.after_tab_change(window, cx);
        }
    }

    /// Opens a graph node's note in a new tab (REQ-GRPH-6, modifier-click).
    fn open_graph_node_in_new_tab(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_note = self
            .graph
            .as_ref()
            .and_then(|g| g.data.nodes.iter().find(|n| n.id == id))
            .is_some_and(|n| n.kind == NodeKind::Note);
        if is_note {
            self.close_graph();
            if self.leave_active_tab(cx) {
                self.stash_active_tab();
                self.add_tab(window, cx);
            }
            self.open_target(
                &RowTarget::Note {
                    path: id.to_string(),
                },
                window,
                cx,
            );
        } else {
            self.log.event("graph", "node is not a note; nothing opens");
        }
        cx.notify();
    }

    /// The tab bar above the note: one button per tab, with its unsaved mark and a close button, and a button for a new
    /// tab (REQ-WIN-5, BV-2).
    fn tab_bar(&self, cx: &mut Context<Self>) -> gpui::Stateful<Div> {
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
                let label = if self.tab_dirty(&tab.payload) {
                    format!("{name}{unsaved_mark}")
                } else {
                    name
                };
                let title = div()
                    .id(("tab-title", i))
                    .px(px(8.))
                    .py(px(2.))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, _window, _cx| {
                            this.tab_drag = Some(id)
                        }),
                    )
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.switch_tab(id, window, cx)
                    }))
                    .child(label);
                let close = div()
                    .id(("tab-close", i))
                    .px(px(4.))
                    .cursor_pointer()
                    .aria_label(close_label.clone())
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.close_tab(id, window, cx)
                    }))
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
            .children(self.close_split_button(cx))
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
    fn new(
        options: LaunchOptions,
        shared: Shared,
        log: Arc<AppLog>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let catalog = english_catalog();
        let themes = builtin_themes();
        let wanted = if options.dark {
            ThemeKind::Dark
        } else {
            ThemeKind::Light
        };
        let theme = themes
            .iter()
            .find(|t| t.kind == wanted)
            .or_else(|| themes.first())
            .cloned()
            .expect("at least one theme ships");
        let palette = palette_of(&theme);
        let placeholder = lookup(&catalog, "editor.placeholder")
            .unwrap_or("")
            .to_string();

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
        let timeout = regolith_markdown_app_model::block_timeout_ms(&[
            &*regolith_markdown_app_model::default_settings(),
        ])
        .map_or(DEFAULT_BLOCK_TIMEOUT, Duration::from_millis);
        // Blocks are drawn in the window's own colors, light or dark (D111).
        let theme_id = if options.dark { "dark" } else { "light" };
        let blocks = Rc::new(RefCell::new(BlockViews::new(theme_id, timeout, 64)));
        blocks.borrow_mut().set_colors(BlockColors::from_rgb(
            theme_id,
            palette.background,
            palette.text,
            palette.muted,
            palette.border,
        ));
        let (registry, graph_requests) = graph_registry();
        let block_views: Rc<RefCell<HashMap<String, (AnyView, f32)>>> =
            Rc::new(RefCell::new(HashMap::new()));
        let block_actions = blocks.borrow().actions();
        let mut view = RootView {
            vault_root: options.vault_root.clone(),
            pdf: None,
            dark: options.dark,
            editor_mode: regolith_markdown_editor_core::EditorMode::LivePreview,
            markdown_style,
            ws: shared.ws.clone(),
            window_id: None,
            session_id: None,
            event_cursor: EventSeq::default(),
            closed_views: Vec::new(),
            other: None,
            divider_drag: None,
            tab_drag: None,
            rename: None,
            restoring: false,
            launch: options.clone(),
            windows: shared.windows.clone(),
            geometry: shared.restore.as_ref().and_then(|l| l.geometry),
            layouts: shared.layouts.clone(),
            last_layout: None,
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
            saved_views: Vec::new(),
            saved_views_stamp: None,
            saved_views_checked: None,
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
            &format!(
                "vault {} theme {}",
                options.vault_root.display(),
                if options.dark { "dark" } else { "light" }
            ),
        );
        let log_path = view.log.path().display().to_string();
        view.status = view.msgf("status.log", &[("path", &log_path)]);
        match &shared.opened {
            Ok(opened) => {
                // The window is a view onto the vault's session (REQ-WIN-1); it holds no vault or index of its own.
                view.window_id = Some(opened.window);
                view.session_id = Some(opened.session);
                view.refresh_files();
                view.event_cursor = view
                    .with_session(|s| {
                        s.events_after(EventSeq::default())
                            .last()
                            .map(|(seq, _)| *seq)
                    })
                    .flatten()
                    .unwrap_or_default();
                view.log
                    .event("vault", &format!("opened, {} files", view.files.len()));
                // The block settings (REQ-BLK-3, REQ-QRY-7): the vault's settings file and the user's, over the defaults.
                let (timeout, query_limit) = load_block_settings(&options.vault_root, &view.log);
                view.blocks.borrow_mut().configure(timeout, query_limit);
            }
            Err(e) => {
                view.log
                    .event("error", &format!("vault did not open: {e:?}"));
                view.status = view.msgf("status.vault_failed", &[("reason", &format!("{e:?}"))]);
            }
        }
        if let Some(saved) = shared.restore.as_ref() {
            view.apply_layout(saved, window, cx);
        }
        // Where the window sits is part of the layout (REQ-WIN-6); focus drives the session's blur snapshot
        // (REQ-WIN-9), which fires when no window of the vault has focus.
        view.geometry = Some(geometry_of(window));
        cx.observe_window_bounds(window, |this, window, _cx| {
            this.geometry = Some(geometry_of(window));
            this.save_layout(false);
        })
        .detach();
        cx.observe_window_activation(window, |this, window, _cx| {
            let (active, id) = (window.is_window_active(), this.window_id);
            if let Some(id) = id {
                this.with_session(|s| s.window_focus_changed(id, active, now_ms()));
            }
        })
        .detach();
        // The editor takes the keyboard from the start, so Ctrl+S and typing work before any click.
        view.editor().update(cx, |ed, cx| ed.focus(window, cx));
        // Drawings finish on a worker thread; this tick moves them into the cards (about 20 times a second
        // while anything is pending, and cheap otherwise).
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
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
            weak.update(cx, |this, cx| {
                this.remember_folds(cx);
                this.save_layout(true);
                // The session saves what is unsaved and is released with its last window (REQ-WIN-1).
                if let Some(id) = this.window_id {
                    this.windows.borrow_mut().remove(&id);
                    let closed = this
                        .ws
                        .borrow_mut()
                        .close_window(id, Some(UnsavedChoice::Save));
                    this.log.event("window", &format!("closed: {closed:?}"));
                }
            })
            .ok();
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
            .map(|h| TocEntry {
                level: h.level,
                text: h.text.clone(),
                offset: h.range.start,
            })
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
        self.with_session(|session| {
            let index = session.index();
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
        })
        .unwrap_or_default()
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
        let folder = self
            .open_ref()
            .and_then(|o| graphfilter::folder_prefix_of(o.path.as_str()));
        if let Some(g) = self.graph.as_mut() {
            change(&mut g.filter, folder);
        }
        self.refresh_graph(cx);
    }

    /// Makes `id` the node under the pointer and reads its preview (REQ-GRPH-6). Only note nodes have one. The read
    /// is bounded to four lines and 200 characters, and a note that cannot be read has none.
    fn set_graph_hover(&mut self, id: String, cx: &mut Context<Self>) {
        let is_note = self.graph.as_ref().is_some_and(|g| {
            g.data
                .nodes
                .iter()
                .any(|n| n.id == id && n.kind == NodeKind::Note)
        });
        let preview = if is_note {
            // A preview reads the note from disk through the session (it may be a note that is not open).
            VaultPath::new(&id)
                .ok()
                .and_then(|p| self.with_session(|s| s.read_file(&p).ok()).flatten())
                .map(|file| {
                    (
                        id.clone(),
                        graphfilter::preview_excerpt(&String::from_utf8_lossy(&file.bytes), 4, 200),
                    )
                })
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
        let version = self.with_session(|s| s.index().version()).unwrap_or(0);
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
                ..
            } => graphview::local_view(&full, centre, *depth, *direction),
        };
        let (data, notice) =
            graphfilter::shown_graph(&scoped, vault_nodes, &g.filter, LARGE_GRAPH_NODES);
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
        let root: Option<std::path::PathBuf> = self.session_id.map(|_| self.vault_root.clone());
        // The first layout of a graph starts from its cached positions when there are some (REQ-GRPH-7).
        let mut previous = if g.positions.is_empty() {
            root.as_deref()
                .and_then(|r| read_layout_cache(r, &key))
                .unwrap_or_default()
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
            self.open_target(
                &RowTarget::Note {
                    path: id.to_string(),
                },
                window,
                cx,
            );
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
        let flags: &[&str] = if self.open_ref().is_some() {
            &["note.open"]
        } else {
            &[]
        };
        let context = regolith_markdown_app_model::Context::with(flags);
        let before = self.graph_requests.load(Ordering::SeqCst);
        if self
            .registry
            .dispatch(graphview::LOCAL_GRAPH_COMMAND, &context, Surface::Hotkey)
            .is_err()
        {
            self.log
                .event("command", "the local graph needs an open note");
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
        let whole_vault = matches!(
            self.graph.as_ref().map(|g| &g.scope),
            Some(graphview::Scope::Global)
        );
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
                this.edit_graph_filter(
                    |f, folder| f.folder = if f.folder.is_some() { None } else { folder },
                    cx,
                );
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
        let preview_text = view
            .preview
            .as_ref()
            .map(|(_, text)| text.clone())
            .unwrap_or_default();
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
        let at: std::collections::HashMap<&str, Point> = positions
            .iter()
            .map(|(id, pt)| (id.as_str(), *pt))
            .collect();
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
        let index: std::collections::HashMap<&str, usize> = data
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id.as_str(), i))
            .collect();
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
        let placed: Vec<usize> = (0..data.nodes.len())
            .filter(|&i| screen[i].is_some())
            .collect();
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
            let (Some(ia), Some(ib)) = (index.get(e.from.as_str()), index.get(e.to.as_str()))
            else {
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
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                            // A press on a node drags that node, and does not also drag the map.
                            cx.stop_propagation();
                            this.start_drag(GraphDrag::Node {
                                id: down_id.clone(),
                                last: window_point(ev.position),
                                moved: false,
                            });
                            cx.notify();
                        }),
                    )
                    .on_mouse_move(cx.listener(move |this, _: &MouseMoveEvent, _window, cx| {
                        if this
                            .graph
                            .as_ref()
                            .is_some_and(|g| g.hovered.as_deref() != Some(hover_id.as_str()))
                        {
                            this.set_graph_hover(hover_id.clone(), cx);
                        }
                    }))
                    .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                        // A press that moved is the end of a drag, not a click.
                        if let ClickEvent::Mouse(m) = ev {
                            let (a, b) =
                                (window_point(m.down.position), window_point(m.up.position));
                            if (a.0 - b.0).hypot(a.1 - b.1) > 4.0 {
                                return;
                            }
                        }
                        let m = ev.modifiers();
                        match graphnav::click_action(m.control || m.platform, m.shift, m.alt) {
                            ClickAction::Open => this.open_graph_node(&click_id, window, cx),
                            ClickAction::NewTab => {
                                this.open_graph_node_in_new_tab(&click_id, window, cx)
                            }
                            ClickAction::Split => match this.graph_note_path(&click_id) {
                                Some(path) => {
                                    this.close_graph();
                                    this.split_active(
                                        SplitDirection::Horizontal,
                                        Some(path),
                                        window,
                                        cx,
                                    );
                                }
                                None => {
                                    this.log.event("graph", "node is not a note; nothing opens")
                                }
                            },
                            ClickAction::NewWindow => match this.graph_note_path(&click_id) {
                                Some(path) => this.open_new_window(Some(path), cx),
                                None => {
                                    this.log.event("graph", "node is not a note; nothing opens")
                                }
                            },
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
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseDownEvent, _window, _cx| {
                    this.start_drag(GraphDrag::Pan {
                        last: window_point(ev.position),
                        moved: false,
                    });
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                this.drag_move(
                    window_point(ev.position),
                    ev.pressed_button == Some(MouseButton::Left),
                    cx,
                );
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _window, cx| {
                    this.end_drag(cx);
                }),
            )
            .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, _window, cx| {
                // Scrolling up zooms in. A line is treated as 16 pixels.
                let dy = f32::from(ev.delta.pixel_delta(px(16.)).y);
                this.graph_zoom((1.0 + dy * 0.002).clamp(0.5, 2.0), cx);
            }))
            .child(
                div()
                    .relative()
                    .w(px(MAP_WIDTH))
                    .h(px(MAP_HEIGHT))
                    .children(layer),
            )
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

    /// Toggle a task from a query card, by the verified edit (REQ-TASK-6). The edit is a transaction on the note's
    /// document in the session, so a note open in a tab shows it at once, undo covers it, and the save goes through
    /// the vault's fingerprint check (a note changed on disk is never overwritten).
    fn toggle_block_task(&mut self, task: &IndexedTask, cx: &mut Context<Self>) {
        let Ok(vp) = VaultPath::new(&task.path) else {
            self.log
                .event("task", "toggle refused: the task's note path is not valid");
            return;
        };
        let open_here = self.open_ref().is_some_and(|o| o.path == vp);
        if open_here && self.is_dirty() {
            self.log.event(
                "task",
                "toggle refused: the note has unsaved edits; save it, then toggle again",
            );
            return;
        }
        let Some(window_id) = self.window_id else {
            self.log.event("task", "toggle refused: no vault is open");
            return;
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let today = Clock::from_unix(now, 0, Weekday::Monday).today;
        let Some(Ok((doc, view))) = self.with_session(|s| {
            let doc = s.open_document(&vp)?;
            let view = s.attach_view(window_id, doc)?;
            Ok::<_, WorkspaceError>((doc, view))
        }) else {
            self.log
                .event("task", "toggle refused: the note could not be opened");
            return;
        };
        let old_text = self
            .with_session(|s| s.editor(doc).map(|e| e.text()))
            .flatten()
            .unwrap_or_default();
        let change = match toggle_task_bytes(old_text.as_bytes(), task, today) {
            Ok(bytes) => String::from_utf8(bytes)
                .ok()
                .and_then(|new_text| sync::diff_change(&old_text, &new_text)),
            Err(msg) => {
                self.log.event("task", &msg);
                self.release_view(view);
                return;
            }
        };
        let Some(change) = change else {
            self.release_view(view);
            return;
        };
        let tx = regolith_markdown_editor_core::Transaction::single(
            change.range,
            &change.insert,
            Selection::caret(0),
            regolith_markdown_editor_core::Origin::Command,
        );
        let applied = self.with_session(|s| s.apply(view, tx));
        let saved = match applied {
            Some(Ok(_)) => self.with_session(|s| s.save(doc)),
            _ => None,
        };
        match (&applied, saved) {
            (
                Some(Ok(applied)),
                Some(Ok(SaveResult::Saved | SaveResult::SavedAfterMerge | SaveResult::Unchanged)),
            ) => {
                self.log.event(
                    "task",
                    &format!("toggled line {} of {}", task.line + 1, task.path),
                );
                self.show_applied(doc, applied, Some(view), cx);
            }
            (Some(Ok(applied)), Some(Ok(SaveResult::Conflict))) => {
                self.log.event(
                    "task",
                    "toggle not written: the note changed on disk; refresh and try again",
                );
                self.show_applied(doc, applied, Some(view), cx);
            }
            _ => self.log.event("task", "toggle not written"),
        }
        self.release_view(view);
    }

    /// Start new block drawings, create their card views, and move finished drawings into the cards.
    /// Brings an open graph up to date with the folder (REQ-GRPH-4). While the graph is open, the index is
    /// brought up to date every few seconds, so a note changed outside the app shows in the graph. The graph is
    /// laid out again only when the index changed.
    fn poll_graph_index(&mut self, cx: &mut Context<Self>) {
        if self.graph.is_none()
            || self.session_id.is_none()
            || self.index_checked.elapsed() < GRAPH_CHECK_EVERY
        {
            return;
        }
        self.index_checked = Instant::now();
        // The session reads the folder's events and keeps its index current (REQ-WIN-1); the window only asks.
        let version = self
            .with_session(|s| {
                s.pump();
                s.index().version()
            })
            .unwrap_or(0);
        let stale = self
            .graph
            .as_ref()
            .is_some_and(|g| g.index_version != version);
        if stale {
            self.refresh_graph(cx);
        }
    }

    /// Reads the saved task views from the session, at most once a second, so a view file edited outside the app is
    /// seen (REQ-TASK-5). Returns whether they changed, so the query cards that name one are run again at once.
    fn refresh_saved_views(&mut self, now: u64) -> bool {
        if self
            .saved_views_checked
            .is_some_and(|at| now.saturating_sub(at) < 1_000)
        {
            return false;
        }
        self.saved_views_checked = Some(now);
        let Some(Ok(files)) = self.with_session(|s| s.saved_view_files()) else {
            return false;
        };
        let (views, stamp) = saved_views_from(&files);
        if self.saved_views_stamp == Some(stamp) {
            return false;
        }
        self.saved_views = views;
        self.saved_views_stamp = Some(stamp);
        true
    }

    /// Keep the query cards' copy of the index current (REQ-QRY-9, REQ-QRY-12). A copy reads every note's rows, so it
    /// is made only when the open note has a query block: at once the first time, then 250 ms after the last change of
    /// the index and when the day changes. Each query card is then drawn again, and keeps its old rows marked as
    /// refreshing until the new ones arrive.
    fn sync_query_data(&mut self) {
        if !self.blocks.borrow().wants_data() {
            return;
        }
        let now = now_ms();
        let views_changed = self.refresh_saved_views(now);
        let Some(version) = self.with_session(|s| s.index().version()) else {
            return;
        };
        let due = self.blocks.borrow_mut().index_due(version, now);
        if !due && !views_changed {
            return;
        }
        let views = self.saved_views.clone();
        let copy = self.with_session(|s| {
            let rows = regolith_markdown_blocks::query::IndexData::new(s.index(), views);
            regolith_markdown_blocks::query::MemoryData::snapshot(&rows)
        });
        if let Some(copy) = copy {
            let mut blocks = self.blocks.borrow_mut();
            blocks.set_data(Some(Arc::new(copy)));
            blocks.sync_queries();
        }
    }

    fn tick_blocks(&mut self, cx: &mut Context<Self>) {
        self.pump_session(cx);
        self.poll_graph_index(cx);
        self.sync_query_data();
        let new = self.blocks.borrow_mut().take_new_requests();
        let had_new = !new.is_empty();
        let refreshing_label = lookup(&self.catalog, "blocks.refreshing")
            .unwrap_or("")
            .to_string();
        for req in new {
            let state = self
                .blocks
                .borrow()
                .card(&req.id)
                .cloned()
                .unwrap_or_else(|| CardState::placeholder(req.height));
            let actions = Rc::clone(&self.block_actions);
            let card_id = SharedString::from(req.id.clone());
            let ink = self.palette.text;
            let entity = cx.new(|_| BlockCard {
                id: card_id,
                state,
                actions,
                refreshing_label: refreshing_label.clone(),
                ink,
            });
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
        let mut resized = false;
        for id in changed {
            let state = self.blocks.borrow().card(&id).cloned();
            if let (Some(state), Some(entity)) = (state, self.cards.get(&id)) {
                // A card is as tall as its output (D109): the editor reads the height from this map when it lays out.
                let height = state.height;
                let mut views = self.block_views.borrow_mut();
                if let Some(entry) = views.get_mut(&id)
                    && (entry.1 - height).abs() > 0.5
                {
                    entry.1 = height;
                    resized = true;
                }
                drop(views);
                entity.update(cx, |card, cx| {
                    card.state = state;
                    cx.notify();
                });
            }
        }
        if resized {
            // The editor lays out again so the new heights are used.
            self.editor().update(cx, |_, cx| cx.notify());
        }
    }

    fn schedule_autosave(&mut self, cx: &mut Context<Self>) {
        self.edit_seq += 1;
        let seq = self.edit_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(AUTOSAVE_MS))
                .await;
            this.update(cx, |this, cx| {
                if this.edit_seq == seq && this.is_dirty() {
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

    fn remember_folds(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.open_ref().map(|o| o.path.clone()) else {
            return;
        };
        let editor = self.editor().read(cx);
        let headings = editor.folded_headings();
        let callouts: Vec<CalloutFold> = editor
            .callout_folds()
            .into_iter()
            .map(|(key, collapsed)| CalloutFold { key, collapsed })
            .collect();
        // The layout file belongs to the session (REQ-ED-13, REQ-WIN-1). A file that cannot be read is never
        // overwritten, and unchanged folds write nothing.
        let saved = self.with_session(|s| -> Result<(), WorkspaceError> {
            let Some(mut layout) = s.load_layout()? else {
                if headings.is_empty() && callouts.is_empty() {
                    return Ok(());
                }
                let mut layout = VaultLayout::default();
                layout.set_folded_headings(&path, headings);
                layout.set_callout_folds(&path, callouts);
                return s.save_layout(&layout);
            };
            if layout.folded_headings(&path) == headings.as_slice()
                && layout.callout_folds(&path) == callouts.as_slice()
            {
                return Ok(());
            }
            layout.set_folded_headings(&path, headings);
            layout.set_callout_folds(&path, callouts);
            s.save_layout(&layout)
        });
        if let Some(Err(reason)) = saved {
            self.log.event(
                "error",
                &format!("fold state of {} not saved: {reason:?}", path.as_str()),
            );
        }
    }

    /// The saved fold state of a note, from the session's layout; none when there is no layout or it cannot be read.
    fn load_note_folds(&self, path: &VaultPath) -> foldstore::NoteFoldState {
        self.with_session(|s| {
            s.load_layout()
                .ok()
                .flatten()
                .map(|l| foldstore::NoteFoldState {
                    headings: l.folded_headings(path).to_vec(),
                    callouts: l.callout_folds(path).to_vec(),
                })
        })
        .flatten()
        .unwrap_or_default()
    }

    /// Opens a PDF in the pane (REQ-PDF-1, REQ-PDF-2). The bytes come from the vault, and the decoder is the hayro
    /// backend, reached only through the `pdf-core` trait. A file that cannot be shown is still opened in the pane,
    /// which then gives the reason.
    fn open_pdf(&mut self, path: &VaultPath, cx: &mut Context<Self>) {
        let name = path.file_name().to_string();
        let read = self.with_session(|s| s.read_file(path));
        match read.unwrap_or_else(|| Err(WorkspaceError::Unknown("no vault is open".to_string()))) {
            Ok(file) => {
                let view = PdfView::open(&HayroBackend, &file.bytes, None);
                let state = if view.failure().is_some() {
                    "not open"
                } else {
                    "open"
                };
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
                self.status = self.msgf(
                    "status.save_failed",
                    &[("name", &name), ("reason", &format!("{e:?}"))],
                );
            }
        }
        cx.notify();
    }

    /// Whether the open PDF is waiting for a password (REQ-PDF-1).
    fn pdf_is_locked(&self) -> bool {
        self.pdf.as_ref().is_some_and(|pane| {
            matches!(
                pane.view.failure(),
                Some(PdfFailure::PasswordRequired | PdfFailure::WrongPassword)
            )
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
        let read = self.with_session(|s| s.read_file(&path));
        let bytes = match read
            .unwrap_or_else(|| Err(WorkspaceError::Unknown("no vault is open".to_string())))
        {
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
        self.log
            .event("open", &format!("pdf {name} with a password: {state}"));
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
        pane.view
            .set_viewport(f32::from(size.width) * 0.7, f32::from(size.height) - 120.0);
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
            Some(PdfFailure::Failed { reason, .. }) => div()
                .p(px(16.))
                .child(failed_label)
                .child(reason)
                .into_any_element(),
            None => {
                let heights = pane.view.page_heights();
                let visible = pane.view.visible();
                let scale = pane.view.device_scale();
                let zoom_percent = (pane.view.zoom() * scale * 100.0).round() as u32;
                let top: f32 =
                    heights[..visible.start].iter().sum::<f32>() + PAGE_GAP * visible.start as f32;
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
                    let current = pane
                        .images
                        .get(&index)
                        .is_some_and(|d| d.zoom_percent == zoom_percent);
                    if !current
                        && let Some(bitmap) = pane.view.page_bitmap(index)
                        && let Some(image) = page_picture(&bitmap, dark)
                    {
                        pane.images.insert(
                            index,
                            PageDrawn {
                                zoom_percent,
                                width: bitmap.width,
                                height: bitmap.height,
                                image,
                            },
                        );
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

    /// Open a note in the active tab: the session opens the document (shared with any other tab or window that has the
    /// note open) and this tab gets a view of it (REQ-WIN-1, REQ-WIN-2). The tab's earlier note is released first;
    /// it was saved before the tab was left (REQ-ED-3).
    fn open_note(&mut self, path: &VaultPath, cx: &mut Context<Self>) {
        if !self.leave_active_tab(cx) {
            return;
        }
        if path.as_str().to_ascii_lowercase().ends_with(".pdf") {
            self.open_pdf(path, cx);
            return;
        }
        self.pdf = None;
        let (Some(window_id), Some(_)) = (self.window_id, self.session_id) else {
            return;
        };
        let name = path.file_name().to_string();
        self.log.event("open", path.as_str());
        let opened = self.with_session(|s| {
            let doc = s.open_document(path)?;
            let view = s.attach_view(window_id, doc)?;
            Ok::<_, WorkspaceError>((doc, view))
        });
        let (doc, view) = match opened {
            Some(Ok(pair)) => pair,
            Some(Err(WorkspaceError::Open(_))) => {
                self.log
                    .event("error", &format!("{name} is not valid UTF-8"));
                self.status = self.msgf("status.not_utf8", &[("name", &name)]);
                cx.notify();
                return;
            }
            other => {
                let reason = format!("{:?}", other.map(|r| r.map(|_| ())));
                self.log
                    .event("error", &format!("reading {name}: {reason}"));
                self.status = self.msgf(
                    "status.save_failed",
                    &[("name", &name), ("reason", &reason)],
                );
                cx.notify();
                return;
            }
        };
        self.remember_folds(cx);
        if let Some(old) = self.tab_mut().open.take() {
            self.release_view(old.view);
        }
        let version = self
            .with_session(|s| s.document(doc).map(|d| d.version))
            .flatten()
            .unwrap_or_default();
        self.tab_mut().open = Some(OpenNote {
            path: path.clone(),
            doc,
            view,
            map: CrMap::default(),
            version,
        });
        self.reload_view(view, cx);
        let state = self.load_note_folds(path);
        self.editor().update(cx, |ed, cx| {
            ed.set_folded_headings(state.headings, cx);
            ed.set_callout_folds(state.callouts.into_iter().map(|c| (c.key, c.collapsed)), cx);
        });
        self.refresh_outline(cx);
        self.collapsed.clear();
        self.follow_active_note(cx);
        self.status = self.msgf("status.opened", &[("name", &name)]);
        self.log.event("open", &format!("ok {name}"));
        if !self.restoring {
            self.save_layout(false);
        }
        cx.notify();
    }

    /// Save the active tab's document through the session: the vault's fingerprint check, the merge of a change made on
    /// disk meanwhile, and the conflict state all live there (REQ-VLT-5, REQ-WIN-1).
    fn save(&mut self, cx: &mut Context<Self>) {
        self.remember_folds(cx);
        let source = self.editor();
        self.push_editor_edits(&source, cx);
        let Some((path, doc)) = self.open_ref().map(|o| (o.path.clone(), o.doc)) else {
            self.log.event("save", "nothing to save: no note is open");
            self.status = self.msg("status.no_note");
            cx.notify();
            return;
        };
        let name = path.file_name().to_string();
        self.log.event(
            "save",
            &format!("{} : dirty {}", path.as_str(), self.is_dirty()),
        );
        match self.with_session(|s| s.save(doc)) {
            Some(Ok(SaveResult::Saved | SaveResult::Unchanged)) => {
                self.log.event("save", &format!("saved {name}"));
                self.status = self.msgf("status.saved", &[("name", &name)]);
            }
            Some(Ok(SaveResult::SavedAfterMerge)) => {
                // The document now holds the merge; every view of it, this one included, shows it.
                self.log.event(
                    "save",
                    &format!("saved {name} after merging a change made on disk"),
                );
                if let Some(view) = self.open_ref().map(|o| o.view) {
                    self.reload_view(view, cx);
                }
                self.status = self.msgf("status.saved", &[("name", &name)]);
            }
            Some(Ok(SaveResult::Conflict)) => {
                self.log
                    .event("save", &format!("conflict on {name}: nothing written"));
                self.status = self.msgf("status.conflict", &[("name", &name)]);
            }
            other => {
                let reason = format!("{:?}", other.map(|r| r.map(|_| ())));
                self.log.event("error", &format!("saving {name}: {reason}"));
                self.status = self.msgf(
                    "status.save_failed",
                    &[("name", &name), ("reason", &reason)],
                );
            }
        }
        if self.graph.is_some() {
            self.refresh_graph(cx);
        }
        cx.notify();
    }

    /// Save one tab's document when it has unsaved changes. Returns false, with the reason in the status line, when it
    /// cannot be written; the caller then leaves the tab open.
    fn save_tab(&mut self, id: TabId, cx: &mut Context<Self>) -> bool {
        let Some((doc, path)) = self
            .tabs
            .get(id)
            .and_then(|t| t.open.as_ref().map(|o| (o.doc, o.path.clone())))
        else {
            return true;
        };
        if !self
            .with_session(|s| s.document(doc).is_some_and(|d| d.dirty))
            .unwrap_or(false)
        {
            return true;
        }
        match self.with_session(|s| s.save(doc)) {
            Some(Ok(SaveResult::Conflict)) | Some(Err(_)) | None => {
                let name = path.file_name().to_string();
                self.status = self.msgf("status.unsaved_kept", &[("name", &name)]);
                cx.notify();
                false
            }
            Some(Ok(_)) => true,
        }
    }

    // ---- rename (REQ-VLT-7, REQ-WIN-8) ----

    /// Start renaming the open note: a bar takes the new path, Enter shows what will change, Enter again renames.
    fn begin_rename(&mut self, cx: &mut Context<Self>) {
        let Some(from) = self.open_ref().map(|o| o.path.clone()) else {
            return;
        };
        self.rename = Some(RenameState {
            text: from.as_str().to_string(),
            from,
            plan: None,
            error: None,
        });
        cx.notify();
    }

    fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        if self.rename.take().is_some() {
            cx.notify();
        }
    }

    /// Enter in the rename bar. First press: ask the session for the plan (the links that will change) and show it.
    /// Second press: rename, with every link edit, as one session operation that every window sees (REQ-WIN-8).
    fn step_rename(&mut self, cx: &mut Context<Self>) {
        let Some(mut state) = self.rename.take() else {
            return;
        };
        state.error = None;
        let Ok(to) = VaultPath::new(&state.text) else {
            state.error = Some(self.msg("rename.invalid"));
            self.rename = Some(state);
            cx.notify();
            return;
        };
        match state.plan.take() {
            None => {
                let from = state.from.clone();
                match self.with_session(|s| s.plan_rename(&from, &to)) {
                    Some(Ok(plan)) => state.plan = Some(plan),
                    other => {
                        let reason = format!("{:?}", other.map(|r| r.map(|_| ())));
                        state.error = Some(self.msgf("rename.failed", &[("reason", &reason)]));
                    }
                }
                self.rename = Some(state);
            }
            Some(plan) => {
                // The session refuses to rewrite a note with unsaved changes, so the open note is saved first.
                if self.is_dirty() {
                    self.save(cx);
                }
                match self.with_session(|s| s.rename(&plan.from, &plan.to)) {
                    Some(Ok(report)) => {
                        self.log.event(
                            "rename",
                            &format!("{} -> {}", plan.from.as_str(), plan.to.as_str()),
                        );
                        self.sync_tab_paths();
                        self.refresh_files();
                        let notes = report.edited.len().to_string();
                        self.status = self.msgf(
                            "rename.done",
                            &[("name", plan.to.as_str()), ("notes", &notes)],
                        );
                    }
                    other => {
                        let reason = format!("{:?}", other.map(|r| r.map(|_| ())));
                        state.error = Some(self.msgf("rename.failed", &[("reason", &reason)]));
                        self.rename = Some(state);
                    }
                }
            }
        }
        cx.notify();
    }

    /// Every tab shows the path its document has now (a rename moves open documents).
    fn sync_tab_paths(&mut self) {
        let shown: Vec<(ViewId, DocumentId)> = self
            .all_tabs()
            .filter_map(|t| t.open.as_ref().map(|o| (o.view, o.doc)))
            .collect();
        for (view, doc) in shown {
            let current = self
                .with_session(|s| s.document(doc).map(|d| d.path))
                .flatten();
            if let (Some(path), Some(tab)) = (current, self.slot_mut(view))
                && let Some(open) = tab.open.as_mut()
            {
                open.path = path;
            }
        }
    }

    /// The rename bar: the path being typed and, under it, what will happen or what went wrong.
    fn rename_bar(&self) -> Option<Div> {
        let state = self.rename.as_ref()?;
        let p = self.palette;
        let hint = if let Some(error) = &state.error {
            error.clone()
        } else if let Some(plan) = &state.plan {
            let notes: std::collections::BTreeSet<&str> =
                plan.edits.iter().map(|e| e.path.as_str()).collect();
            let mut text = self.msgf(
                "rename.confirm",
                &[
                    ("links", &plan.edits.len().to_string()),
                    ("notes", &notes.len().to_string()),
                ],
            );
            if !plan.ambiguous.is_empty() {
                text.push_str(&self.msgf(
                    "rename.ambiguous",
                    &[("count", &plan.ambiguous.len().to_string())],
                ));
            }
            text
        } else {
            self.msg("rename.hint")
        };
        Some(
            div()
                .flex()
                .flex_col()
                .px(px(8.))
                .py(px(4.))
                .border_b_1()
                .border_color(rgb(p.border))
                .bg(rgb(p.surface))
                .text_color(rgb(p.text))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(self.msg("rename.prompt"))
                        .child(format!("{}\u{258f}", state.text)),
                )
                .child(
                    div()
                        .text_color(rgb(if state.error.is_some() {
                            p.error
                        } else {
                            p.muted
                        }))
                        .child(hint),
                ),
        )
    }

    // ---- opening a vault (REQ-WIN-5) ----

    /// Ask for a folder, then open it as a vault in this window or in a new one.
    fn choose_vault(&mut self, here: bool, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(root) = paths.into_iter().next() else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                this.open_vault_at(root, here, window, cx)
            })
            .ok();
        })
        .detach();
    }

    /// Open `root` in a new window (a second-launch style request, so a vault that is already open gets its window
    /// focused instead), or in this window, which then shows that vault (REQ-WIN-5).
    fn open_vault_at(
        &mut self,
        root: PathBuf,
        here: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let root = regolith_markdown_vault_core::canonical_path(&root).unwrap_or(root);
        if !here {
            let request = LaunchRequest {
                vault: Some(root),
                new_window: true,
            };
            let (ws, windows, layouts) =
                (self.ws.clone(), self.windows.clone(), self.layouts.clone());
            let (options, log) = (self.launch.clone(), self.log.clone());
            cx.spawn(async move |_this, cx| {
                cx.update(|app| {
                    handle_launch_request(app, &request, &ws, &windows, &layouts, &options, &log)
                });
            })
            .detach();
            return;
        }
        let Some(window_id) = self.window_id else {
            return;
        };
        if !self.leave_active_tab(cx) {
            return;
        }
        let opened =
            self.ws
                .borrow_mut()
                .open_vault_in_window(window_id, &root, &SessionOptions::default());
        match opened {
            Ok(opened) => self.adopt_session(opened, root, window, cx),
            Err(e) => {
                self.log
                    .event("error", &format!("the vault did not open: {e:?}"));
                self.status = self.msgf("vault.switch_failed", &[("reason", &format!("{e:?}"))]);
                cx.notify();
            }
        }
    }

    /// This window now shows another vault's session: every tab, pane and per-vault state starts again, and the
    /// vault's saved layout for its first window is restored.
    fn adopt_session(
        &mut self,
        opened: OpenedWindow,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.layouts.borrow_mut().remove(&opened.window);
        self.session_id = Some(opened.session);
        self.window_id = Some(opened.window);
        self.vault_root = root;
        self.tabs = TabList::new();
        self.other = None;
        self.closed_views.clear();
        self.pdf = None;
        self.collapsed.clear();
        self.graph = None;
        self.rename = None;
        self.last_layout = None;
        self.event_cursor = self
            .with_session(|s| {
                s.events_after(EventSeq::default())
                    .last()
                    .map(|(seq, _)| *seq)
            })
            .flatten()
            .unwrap_or_default();
        self.refresh_files();
        self.add_tab(window, cx);
        let saved = self
            .with_session(|s| {
                s.load_layout()
                    .ok()
                    .flatten()
                    .and_then(|l| l.windows.into_iter().next())
            })
            .flatten();
        if let Some(layout) = saved {
            self.apply_layout(&layout, window, cx);
        }
        self.save_layout(false);
        self.log.event("vault", "this window shows another vault");
        cx.notify();
    }

    // ---- windows (REQ-WIN-4, REQ-WIN-5, D99) ----

    /// What a new window of this vault is given to start.
    fn shared_for(
        &self,
        window: WindowId,
        session: SessionId,
        restore: Option<WindowLayout>,
    ) -> Shared {
        Shared {
            ws: self.ws.clone(),
            opened: Ok(OpenedWindow {
                session,
                window,
                created_session: false,
            }),
            restore,
            layouts: self.layouts.clone(),
            windows: self.windows.clone(),
        }
    }

    /// A saved layout with one tab showing `path`.
    fn single_note_layout(path: VaultPath) -> WindowLayout {
        let tab = TabLayout {
            path,
            mode: regolith_markdown_editor_core::EditorMode::LivePreview,
            selections: Vec::new(),
            scroll: 0.0,
            folds: Vec::new(),
        };
        panes::to_window_layout(
            &Panes {
                first: regolith_markdown_workspace::PaneLayout {
                    tabs: vec![tab],
                    active: 0,
                },
                second: None,
            },
            None,
        )
    }

    /// Open another window on this vault, showing `path` when one is given (REQ-WIN-5). The window shares the
    /// session: no second index or watcher (REQ-WIN-10).
    fn open_new_window(&mut self, path: Option<VaultPath>, cx: &mut Context<Self>) {
        let Some(session) = self.session_id else {
            return;
        };
        let window_id = match self.ws.borrow_mut().new_window(session) {
            Ok(id) => id,
            Err(e) => {
                self.log
                    .event("error", &format!("a new window did not open: {e:?}"));
                return;
            }
        };
        let shared = self.shared_for(window_id, session, path.map(Self::single_note_layout));
        let (options, log, windows) = (self.launch.clone(), self.log.clone(), self.windows.clone());
        self.log.event("window", "new window on this vault");
        cx.spawn(async move |_this, cx| {
            cx.update(|app| open_root_window(app, options, shared, log, &windows));
        })
        .detach();
    }

    /// Move the active tab to a new window (REQ-WIN-5). The workspace moves the view; the new window opens the note
    /// from a layout of its own, and the moved view is released once that window holds the document.
    fn move_active_tab_to_new_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(session), Some((view, path))) = (
            self.session_id,
            self.open_ref().map(|o| (o.view, o.path.clone())),
        ) else {
            return;
        };
        if !self.leave_active_tab(cx) {
            return;
        }
        let moved = self.ws.borrow_mut().move_tab_to_new_window(view);
        let (new_window, moved_view) = match moved {
            Ok(pair) => pair,
            Err(e) => {
                self.log
                    .event("error", &format!("the tab did not move: {e:?}"));
                return;
            }
        };
        self.drop_active_tab(window, cx);
        let shared = self.shared_for(new_window, session, Some(Self::single_note_layout(path)));
        let (options, log, windows, ws) = (
            self.launch.clone(),
            self.log.clone(),
            self.windows.clone(),
            self.ws.clone(),
        );
        cx.spawn(async move |_this, cx| {
            cx.update(|app| open_root_window(app, options, shared, log, &windows));
            // The new window has its own view of the note by now; the moved one is not shown anywhere.
            // Two statements: a `borrow()` kept alive by an `if let` would make the `borrow_mut` below panic.
            let session_id = ws.borrow().session_of(new_window);
            if let Some(session_id) = session_id {
                let mut workspace = ws.borrow_mut();
                if let Some(s) = workspace.session_mut(session_id) {
                    let _ = s.close_view(moved_view, Some(UnsavedChoice::Save));
                }
            }
        })
        .detach();
        self.log.event("tab", "moved to a new window");
    }

    /// Move the active tab to another open window of this process (REQ-WIN-5), the next one after this.
    fn move_active_tab_to_next_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(me), Some(view)) = (self.window_id, self.open_ref().map(|o| o.view)) else {
            return;
        };
        let mut ids: Vec<WindowId> = self.windows.borrow().keys().copied().collect();
        ids.sort();
        let Some(target) = ids
            .iter()
            .copied()
            .find(|id| *id > me)
            .or_else(|| ids.iter().copied().find(|id| *id != me))
        else {
            self.log.event("tab", "no other window to move the tab to");
            return;
        };
        if !self.leave_active_tab(cx) {
            return;
        }
        let moved = self.ws.borrow_mut().move_tab_to_window(view, target);
        let new_view = match moved {
            Ok(v) => v,
            Err(e) => {
                self.log
                    .event("error", &format!("the tab did not move: {e:?}"));
                return;
            }
        };
        self.drop_active_tab(window, cx);
        let handle = self.windows.borrow().get(&target).copied();
        if let Some(handle) = handle {
            cx.spawn(async move |_this, cx| {
                cx.update(|app| {
                    let _ = handle.update(app, |root, window, cx| {
                        root.adopt_view(new_view, window, cx);
                        window.activate_window();
                    });
                });
            })
            .detach();
        }
        self.log.event("tab", "moved to another window");
    }

    /// Remove the active tab from this window without releasing its view (it has moved elsewhere). The window keeps
    /// at least one tab.
    fn drop_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stash_active_tab();
        if let Some(id) = self.tabs.active().map(|t| t.id) {
            self.tabs.take(id);
        }
        if self.tabs.is_empty() {
            self.add_tab(window, cx);
        } else {
            self.after_tab_change(window, cx);
        }
    }

    /// Show a view that another window handed over: a new tab on the note, keeping the view and so the document's
    /// history (REQ-WIN-2).
    fn adopt_view(&mut self, view: ViewId, window: &mut Window, cx: &mut Context<Self>) {
        let info = self
            .with_session(|s| {
                let doc = s.document_of(view)?;
                let info = s.document(doc)?;
                Some((doc, info.path, info.version))
            })
            .flatten();
        let Some((doc, path, version)) = info else {
            return;
        };
        if !self.leave_active_tab(cx) {
            return;
        }
        self.stash_active_tab();
        self.add_tab(window, cx);
        self.tab_mut().open = Some(OpenNote {
            path,
            doc,
            view,
            map: CrMap::default(),
            version,
        });
        self.reload_view(view, cx);
        self.after_tab_change(window, cx);
    }

    /// The path of a graph node when it is a note.
    fn graph_note_path(&self, id: &str) -> Option<VaultPath> {
        let is_note = self
            .graph
            .as_ref()
            .and_then(|g| g.data.nodes.iter().find(|n| n.id == id))
            .is_some_and(|n| n.kind == NodeKind::Note);
        if is_note {
            VaultPath::new(id).ok()
        } else {
            None
        }
    }

    // ---- splits (REQ-WIN-5, D99) ----

    /// The button that closes the split, in the tab bar while the column is split.
    fn close_split_button(&self, cx: &mut Context<Self>) -> Option<gpui::Stateful<Div>> {
        self.other.as_ref()?;
        let label = self.msg("pane.close_split");
        Some(
            div()
                .id("close-split")
                .px(px(6.))
                .cursor_pointer()
                .aria_label(label.clone())
                .on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.close_split(window, cx)),
                )
                .child(label),
        )
    }

    /// Split the centre column and show `path` (the open note when none is given) in the new pane, which takes the
    /// keyboard. With a split already showing, the note opens in the other pane instead. The new pane holds its own
    /// view of the note, so edits in either pane reach the other through the session (REQ-WIN-2).
    fn split_active(
        &mut self,
        direction: SplitDirection,
        path: Option<VaultPath>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = path.or_else(|| self.open_ref().map(|o| o.path.clone()));
        if self.other.is_some() {
            self.switch_pane(window, cx);
            if let Some(path) = path {
                self.open_note(&path, cx);
            }
            return;
        }
        if !self.leave_active_tab(cx) {
            return;
        }
        self.stash_active_tab();
        let id = self.add_tab(window, cx);
        if let Some(path) = &path {
            self.open_note(path, cx);
        }
        self.stash_active_tab();
        let Some(tab) = self.tabs.take(id) else {
            return;
        };
        let mut tabs = TabList::new();
        tabs.adopt(tab.payload);
        self.other = Some(OtherPane {
            tabs,
            direction,
            ratio: 0.5,
            focused_is_second: false,
        });
        self.after_tab_change(window, cx);
        // The new pane takes the keyboard.
        self.switch_pane(window, cx);
        self.log.event("pane", "split");
    }

    /// Give the keyboard to the other pane (REQ-WIN-5). The focused pane's PDF pane and folded outline go back on
    /// its active tab first.
    fn switch_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.other.is_none() {
            return;
        }
        self.stash_active_tab();
        if let Some(other) = self.other.as_mut() {
            std::mem::swap(&mut self.tabs, &mut other.tabs);
            other.focused_is_second = !other.focused_is_second;
        }
        self.after_tab_change(window, cx);
    }

    /// Close the split: the other pane's tabs join this pane's, and the tab that was active there stays active.
    fn close_split(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut other) = self.other.take() else {
            return;
        };
        self.stash_active_tab();
        self.tabs.merge_from(&mut other.tabs);
        self.after_tab_change(window, cx);
        self.log.event("pane", "split closed");
    }

    /// The unfocused pane: its own tab strip, and under it the active tab's note, or the PDF as last drawn. A click on
    /// the pane gives it the keyboard; a click on one of its tabs also shows that tab (REQ-WIN-5).
    fn unfocused_pane(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let other = self.other.as_ref()?;
        let active = other.tabs.active()?;
        let tab = &active.payload;
        let p = self.palette;
        let unsaved_mark = self.msg("tab.unsaved_mark");
        let strip: Vec<AnyElement> = other
            .tabs
            .tabs()
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let id = t.id;
                let name = t
                    .payload
                    .open
                    .as_ref()
                    .map(|o| o.path.file_name().to_string())
                    .or_else(|| {
                        t.payload
                            .pdf
                            .as_ref()
                            .map(|d| d.path.file_name().to_string())
                    })
                    .unwrap_or_else(|| self.msg("tab.untitled"));
                let label = if self.tab_dirty(&t.payload) {
                    format!("{name}{unsaved_mark}")
                } else {
                    name
                };
                div()
                    .id(("pane-other-tab", i))
                    .px(px(8.))
                    .py(px(2.))
                    .cursor_pointer()
                    .text_color(rgb(if id == active.id { p.text } else { p.muted }))
                    .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                        this.switch_pane(window, cx);
                        this.switch_tab(id, window, cx);
                    }))
                    .child(label)
                    .into_any_element()
            })
            .collect();
        let body: AnyElement = match &tab.pdf {
            // The pages already drawn, at their logical size. Scrolling and zoom need the pane to be focused.
            Some(pdf) => {
                let scale = window.scale_factor().max(0.1);
                let mut pages: Vec<usize> = pdf.images.keys().copied().collect();
                pages.sort_unstable();
                let mut column = div().flex().flex_col().items_center().gap_2().p(px(8.));
                for index in pages {
                    if let Some(drawn) = pdf.images.get(&index) {
                        column = column.child(
                            img(drawn.image.clone())
                                .w(px(drawn.width as f32 / scale))
                                .h(px(drawn.height as f32 / scale)),
                        );
                    }
                }
                column.into_any_element()
            }
            None => div()
                .max_w(px(760.))
                .mx_auto()
                .px(px(24.))
                .py(px(16.))
                .text_size(px(16.))
                .text_color(rgb(p.text))
                .child(tab.editor.clone())
                .into_any_element(),
        };
        Some(
            div()
                .id("pane-other")
                .flex()
                .flex_col()
                .overflow_hidden()
                .min_w(px(0.))
                .min_h(px(0.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, window, cx| {
                        this.switch_pane(window, cx)
                    }),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_1()
                        .border_b_1()
                        .border_color(rgb(p.border))
                        .bg(rgb(p.surface))
                        .children(strip),
                )
                .child(
                    div()
                        .id("note-scroll-other")
                        .track_scroll(&tab.scroll)
                        .flex_1()
                        .overflow_y_scroll()
                        .child(body),
                )
                .into_any_element(),
        )
    }

    /// The centre column: the focused pane alone, or the two panes side by side or one above the other, the first
    /// pane taking its share of the column, with a divider between them that can be dragged (REQ-WIN-5).
    fn note_columns(
        &self,
        window: &Window,
        focused: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(other) = self.other.as_ref() else {
            return focused;
        };
        let Some(unfocused) = self.unfocused_pane(window, cx) else {
            return focused;
        };
        let p = self.palette;
        let ratio = panes::clamp_ratio(other.ratio);
        let vertical = other.direction == SplitDirection::Vertical;
        let focused = div()
            .flex()
            .flex_col()
            .overflow_hidden()
            .min_w(px(0.))
            .min_h(px(0.))
            .child(focused);
        let (first, second) = if other.focused_is_second {
            (unfocused, focused.into_any_element())
        } else {
            (focused.into_any_element(), unfocused)
        };
        let divider = div()
            .id("split-divider")
            .flex_none()
            .bg(rgb(p.border))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                    let pos = if vertical {
                        f32::from(ev.position.y)
                    } else {
                        f32::from(ev.position.x)
                    };
                    this.divider_drag = Some(DividerDrag {
                        start_ratio: ratio,
                        start_pos: pos,
                    });
                    cx.notify();
                }),
            );
        let (first, divider, second) = if vertical {
            (
                div()
                    .w_full()
                    .h(gpui::relative(ratio))
                    .flex()
                    .flex_col()
                    .child(first),
                divider.h(px(5.)).w_full(),
                div().w_full().flex_1().flex().flex_col().child(second),
            )
        } else {
            (
                div()
                    .h_full()
                    .w(gpui::relative(ratio))
                    .flex()
                    .flex_col()
                    .child(first),
                divider.w(px(5.)).h_full(),
                div().h_full().flex_1().flex().flex_col().child(second),
            )
        };
        let mut row = div()
            .flex_1()
            .h_full()
            .flex()
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, window, cx| {
                this.drag_divider(ev, vertical, window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _window, cx| this.end_divider_drag(cx)),
            );
        if vertical {
            row = row.flex_col();
        }
        row.child(first)
            .child(divider)
            .child(second)
            .into_any_element()
    }

    /// Move the divider with the pointer while the button is down. A move with the button up ends the drag (the
    /// release happened outside the window).
    fn drag_divider(
        &mut self,
        ev: &MouseMoveEvent,
        vertical: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.divider_drag else {
            return;
        };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.end_divider_drag(cx);
            return;
        }
        let viewport = window.viewport_size();
        let (pos, total) = if vertical {
            (
                f32::from(ev.position.y),
                f32::from(viewport.height) - SPLIT_CHROME_PX,
            )
        } else {
            (
                f32::from(ev.position.x),
                f32::from(viewport.width) - SIDE_PANELS_PX,
            )
        };
        let ratio = panes::ratio_from_drag(drag.start_ratio, pos - drag.start_pos, total);
        if let Some(other) = self.other.as_mut() {
            other.ratio = ratio;
        }
        cx.notify();
    }

    /// The pointer was released: a tab dragged clear of the bar or the window becomes a window of its own.
    fn finish_tab_drag(&mut self, ev: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.tab_drag.take() else {
            return;
        };
        let viewport = window.viewport_size();
        let tear = crate::tabs::is_tear_off(
            f32::from(ev.position.x),
            f32::from(ev.position.y),
            f32::from(viewport.width),
            f32::from(viewport.height),
            TAB_BAR_PX,
            TEAR_OFF_PX,
        );
        if !tear {
            return;
        }
        if self.tabs.active().map(|t| t.id) != Some(id) {
            self.switch_tab(id, window, cx);
        }
        self.move_active_tab_to_new_window(window, cx);
    }

    /// The divider was let go: the new share is part of the layout.
    fn end_divider_drag(&mut self, cx: &mut Context<Self>) {
        if self.divider_drag.take().is_some() {
            self.save_layout(false);
            cx.notify();
        }
    }

    /// A pane's tabs as the layout stores them. Tabs with no note are left out; the active index follows.
    fn pane_layout(&self, tabs: &TabList<NoteTab>) -> regolith_markdown_workspace::PaneLayout {
        let active_id = tabs.active().map(|t| t.id);
        let mut out = Vec::new();
        let mut active = 0usize;
        for tab in tabs.tabs() {
            let Some(open) = tab.payload.open.as_ref() else {
                continue;
            };
            if Some(tab.id) == active_id {
                active = out.len();
            }
            let selections = self
                .with_session(|s| s.view_selections(open.view))
                .unwrap_or_default();
            out.push(TabLayout {
                path: open.path.clone(),
                mode: self.editor_mode,
                selections,
                scroll: f32::from(-tab.payload.scroll.offset().y).max(0.0),
                folds: Vec::new(),
            });
        }
        regolith_markdown_workspace::PaneLayout { tabs: out, active }
    }

    /// Write every window's layout (tabs, active tab, selections, scroll, split) through the session, when this
    /// window's layout changed since it was last written (AC-WIN-5). The other data in the layout file (the folds)
    /// is kept.
    fn save_layout(&mut self, remove_this_window: bool) {
        let Some(window_id) = self.window_id else {
            return;
        };
        let (own, other) = match self.other.as_ref() {
            Some(o) => (
                self.pane_layout(&self.tabs),
                Some((o.direction, o.ratio, self.pane_layout(&o.tabs))),
            ),
            None => (self.pane_layout(&self.tabs), None),
        };
        // Physical order: the first pane is the left or top one.
        let panes = match (self.other.as_ref(), other) {
            (Some(o), Some((direction, ratio, theirs))) if o.focused_is_second => Panes {
                first: theirs,
                second: Some((direction, ratio, own)),
            },
            (_, Some((direction, ratio, theirs))) => Panes {
                first: own,
                second: Some((direction, ratio, theirs)),
            },
            _ => Panes {
                first: own,
                second: None,
            },
        };
        let layout = panes::to_window_layout(&panes, self.geometry);
        if !remove_this_window && self.last_layout.as_ref() == Some(&layout) {
            return;
        }
        let Some(session) = self.session_id else {
            return;
        };
        let all: Vec<WindowLayout> = {
            let mut map = self.layouts.borrow_mut();
            map.insert(window_id, (session, layout.clone()));
            let mine = |map: &std::collections::BTreeMap<WindowId, (SessionId, WindowLayout)>| -> Vec<WindowLayout> {
                map.values().filter(|(s, _)| *s == session).map(|(_, l)| l.clone()).collect()
            };
            let all = mine(&map);
            if remove_this_window && all.len() > 1 {
                map.remove(&window_id);
            }
            all
        };
        let saved = self.with_session(|s| -> Result<(), WorkspaceError> {
            let mut file = s.load_layout()?.unwrap_or_default();
            file.windows = all;
            s.save_layout(&file)
        });
        if let Some(Err(e)) = saved {
            self.log.event("error", &format!("layout not saved: {e:?}"));
        } else {
            self.last_layout = Some(layout);
        }
    }

    /// Open one saved tab in a new tab of this window: the note, the selection and the scroll position.
    fn restore_tab(
        &mut self,
        saved: &TabLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<crate::tabs::TabId> {
        self.stash_active_tab();
        let id = self.add_tab(window, cx);
        self.open_note(&saved.path, cx);
        let opened = self.open_ref().map(|o| (o.view, o.map.clone()));
        let Some((view, map)) = opened else {
            if self.pdf.is_none() {
                // The file is gone or cannot be shown: no empty tab is left behind for it.
                self.tabs.take(id);
                return None;
            }
            return Some(id);
        };
        if let Some(sel) = saved.selections.first() {
            let (anchor, head) = map.selection_to_editor(sel);
            self.editor()
                .update(cx, |ed, cx| ed.set_selection(anchor, head, cx));
            self.with_session(|s| s.set_view_selections(view, saved.selections.clone()));
        }
        self.scroll().set_offset(point(px(0.), px(-saved.scroll)));
        Some(id)
    }

    /// Restore a saved window: its panes, tabs, active tabs and split (AC-WIN-5). A note that no longer exists is
    /// skipped. The window's first, empty tab is removed once something was restored.
    fn apply_layout(&mut self, layout: &WindowLayout, window: &mut Window, cx: &mut Context<Self>) {
        self.restoring = true;
        self.apply_layout_inner(layout, window, cx);
        self.restoring = false;
        self.save_layout(false);
    }

    fn apply_layout_inner(
        &mut self,
        layout: &WindowLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panes = panes::from_node(&layout.root);
        let initial = self.tabs.tabs().first().map(|t| t.id);
        let mut restored = Vec::new();
        for saved in &panes.first.tabs {
            if let Some(id) = self.restore_tab(saved, window, cx) {
                restored.push(id);
            }
        }
        if restored.is_empty() {
            return;
        }
        if let Some(id) = initial {
            self.tabs.take(id);
        }
        if let Some(id) = restored
            .get(panes.first.active.min(restored.len() - 1))
            .copied()
        {
            self.stash_active_tab();
            self.tabs.activate(id);
        }
        if let Some((direction, ratio, second)) = &panes.second {
            let mut tabs = TabList::new();
            let mut ids = Vec::new();
            for saved in &second.tabs {
                if let Some(id) = self.restore_tab(saved, window, cx) {
                    self.stash_active_tab();
                    if let Some(tab) = self.tabs.take(id) {
                        ids.push(tabs.adopt(tab.payload));
                    }
                }
            }
            if let Some(id) = ids
                .get(second.active.min(ids.len().saturating_sub(1)))
                .copied()
            {
                tabs.activate(id);
            }
            if !ids.is_empty() {
                self.other = Some(OtherPane {
                    tabs,
                    direction: *direction,
                    ratio: *ratio,
                    focused_is_second: false,
                });
            }
            if let Some(id) = restored
                .get(panes.first.active.min(restored.len() - 1))
                .copied()
            {
                self.tabs.activate(id);
            }
        }
        if let Some(mode) = panes.first.tabs.get(panes.first.active).map(|t| t.mode) {
            self.apply_editor_mode(mode, cx);
        }
        self.after_tab_change(window, cx);
    }

    /// The bar shown while the active tab's document is in conflict with the file on disk (REQ-VLT-5): keep the text
    /// here, take the file on disk, or keep both by saving this text as a copy.
    fn conflict_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let doc = self.open_ref().map(|o| o.doc)?;
        let in_conflict = self.with_session(|s| s.conflict(doc).is_some())?;
        if !in_conflict {
            return None;
        }
        let p = self.palette;
        let name = self
            .open_ref()
            .map(|o| o.path.file_name().to_string())
            .unwrap_or_default();
        let message = self.msgf("conflict.message", &[("name", &name)]);
        let button =
            |id: &'static str, label: String, choice: ConflictChoice, cx: &mut Context<Self>| {
                div()
                    .id(id)
                    .px(px(8.))
                    .py(px(2.))
                    .cursor_pointer()
                    .border_1()
                    .border_color(rgb(p.border))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _window, cx| {
                        this.resolve_conflict(choice.clone(), cx)
                    }))
                    .child(label)
            };
        let copy_path = self.open_ref().and_then(|o| {
            let stem = o
                .path
                .as_str()
                .strip_suffix(".md")
                .unwrap_or(o.path.as_str());
            VaultPath::new(&format!("{stem} (my copy).md")).ok()
        });
        let mut bar = div()
            .flex()
            .flex_row()
            .gap_2()
            .items_center()
            .px(px(8.))
            .py(px(4.))
            .border_b_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.surface))
            .text_color(rgb(p.error))
            .child(message)
            .child(button(
                "conflict-mine",
                self.msg("conflict.keep_mine"),
                ConflictChoice::Overwrite,
                cx,
            ))
            .child(button(
                "conflict-theirs",
                self.msg("conflict.take_theirs"),
                ConflictChoice::Reload,
                cx,
            ));
        if let Some(copy) = copy_path {
            bar = bar.child(button(
                "conflict-copy",
                self.msg("conflict.save_copy"),
                ConflictChoice::SaveCopy(copy),
                cx,
            ));
        }
        Some(bar)
    }

    /// Carry out the user's choice for the active tab's document, then show the text the document now has.
    fn resolve_conflict(&mut self, choice: ConflictChoice, cx: &mut Context<Self>) {
        let Some((doc, view)) = self.open_ref().map(|o| (o.doc, o.view)) else {
            return;
        };
        match self.with_session(|s| s.resolve_conflict(doc, choice)) {
            Some(Ok(())) => {
                self.log.event("conflict", "resolved");
                self.reload_view(view, cx);
            }
            other => self.log.event(
                "error",
                &format!("conflict not resolved: {:?}", other.map(|r| r.map(|_| ()))),
            ),
        }
        cx.notify();
    }

    /// Detach a view that no tab shows. Its document is released when it was the last view (saved first).
    fn release_view(&mut self, view: ViewId) {
        self.with_session(|s| s.close_view(view, Some(UnsavedChoice::Save)));
    }

    fn follow_wiki_link(&mut self, target: &str, cx: &mut Context<Self>) {
        let from = self
            .open_ref()
            .map(|o| o.path.clone())
            .or_else(|| self.files.first().cloned());
        let Some(from) = from else {
            return;
        };
        let resolved = self.with_session(|s| s.resolve_link(&from, target));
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
        // A new frame: the blocks the editor asks for in it are the ones on the page now.
        self.blocks.borrow_mut().next_frame();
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
            .open_ref()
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
            .child(
                div()
                    .px(px(10.))
                    .py(px(8.))
                    .text_color(rgb(p.muted))
                    .child(self.msg("sidebar.files")),
            )
            .children(tree_rows.into_iter().enumerate().map(|(i, row)| {
                let indent = px(8. + 14. * row.depth as f32);
                let path = row.path.clone();
                let line = div()
                    .id(("tree-row", i))
                    .flex()
                    .flex_row()
                    .items_center()
                    .pl(indent)
                    .py(px(2.));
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
                                .child(if expanded {
                                    chevron_down
                                } else {
                                    chevron_right
                                }),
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
                            .text_color(rgb(if path.ends_with(".md") {
                                p.text
                            } else {
                                p.muted
                            }))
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
            .child(
                div()
                    .px(px(10.))
                    .py(px(8.))
                    .text_color(rgb(p.muted))
                    .child(self.msg("outline.title")),
            )
            .children(if outline_rows.is_empty() {
                vec![
                    div()
                        .px(px(10.))
                        .text_color(rgb(p.muted))
                        .child(self.msg("outline.empty"))
                        .into_any_element(),
                ]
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
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, _window, cx| {
                                            this.log
                                                .event("click", &format!("outline fold {path:?}"));
                                            toggle_collapsed(&mut this.collapsed, &path);
                                            cx.notify();
                                        },
                                    ))
                                    .child(marker),
                            )
                            .child(
                                div()
                                    .id(("outline-text", i))
                                    .cursor_pointer()
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, window, cx| {
                                            this.log.event(
                                                "click",
                                                &format!("outline jump to {offset}"),
                                            );
                                            this.jump_to(offset, window, cx);
                                        },
                                    ))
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
            let focused = div()
                .flex_1()
                .h_full()
                .flex()
                .flex_col()
                .child(tab_bar)
                .children(self.conflict_bar(cx))
                .children(self.rename_bar())
                .child(center)
                .into_any_element();
            self.note_columns(window, focused, cx)
        };
        div()
            .key_context("Root")
            .track_focus(&self.focus)
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, window, cx| {
                    this.finish_tab_drag(ev, window, cx)
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, ev: &MouseUpEvent, window, cx| {
                    this.finish_tab_drag(ev, window, cx)
                }),
            )
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let k = &ev.keystroke;
                let m = &k.modifiers;
                let shown = describe_key(
                    &k.key,
                    m.control,
                    m.alt,
                    m.platform,
                    m.function,
                    &k.unparse(),
                );
                this.log
                    .event("key", &format!("{shown} held {}", ev.is_held));
                // The rename bar takes the keys while it is open.
                if this.rename.is_some() && !(m.control || m.platform || m.alt) {
                    match k.key.as_str() {
                        "enter" => this.step_rename(cx),
                        "escape" => this.cancel_rename(cx),
                        "backspace" => {
                            if let Some(state) = this.rename.as_mut() {
                                state.text.pop();
                                state.plan = None;
                                state.error = None;
                            }
                            cx.notify();
                        }
                        _ => {
                            if let (Some(state), Some(text)) =
                                (this.rename.as_mut(), k.key_char.as_ref())
                            {
                                state.text.extend(text.chars().filter(|c| !c.is_control()));
                                state.plan = None;
                                state.error = None;
                            }
                            cx.notify();
                        }
                    }
                    return;
                }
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
                            if let (Some(pane), Some(text)) =
                                (this.pdf.as_mut(), k.key_char.as_ref())
                            {
                                pane.password
                                    .extend(text.chars().filter(|c| !c.is_control()));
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
                if this.is_dirty() {
                    this.save(cx);
                } else {
                    this.log
                        .event("save", "nothing to save: the note has no changes");
                }
            }))
            .on_action(cx.listener(|this, _: &NewTab, window, cx| this.new_tab(window, cx)))
            .on_action(cx.listener(|this, _: &SplitRight, window, cx| {
                this.split_active(SplitDirection::Horizontal, None, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SplitDown, window, cx| {
                this.split_active(SplitDirection::Vertical, None, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SwitchPane, window, cx| this.switch_pane(window, cx)))
            .on_action(cx.listener(|this, _: &CloseSplit, window, cx| this.close_split(window, cx)))
            .on_action(
                cx.listener(|this, _: &NewWindow, _window, cx| this.open_new_window(None, cx)),
            )
            .on_action(cx.listener(|this, _: &RenameNote, _window, cx| this.begin_rename(cx)))
            .on_action(cx.listener(|this, _: &OpenVaultHere, window, cx| {
                this.choose_vault(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenVaultNewWindow, window, cx| {
                this.choose_vault(false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &MoveTabToNewWindow, window, cx| {
                this.move_active_tab_to_new_window(window, cx)
            }))
            .on_action(cx.listener(|this, _: &MoveTabToNextWindow, window, cx| {
                this.move_active_tab_to_next_window(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ReopenClosedTab, window, cx| {
                this.reopen_closed_tab(window, cx)
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                if let Some(id) = this.tabs.active().map(|t| t.id) {
                    this.close_tab(id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CycleEditorMode, _window, cx| {
                this.cycle_editor_mode(cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleTheme, _window, cx| {
                this.toggle_theme(cx);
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
                    .child(div().flex_1().child(title))
                    .child(graph_button)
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
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .child(sidebar)
                    .child(middle)
                    .child(outline_panel),
            )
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

/// Open a window on the process's workspace and remember its handle (REQ-WIN-4). The saved geometry is used when
/// the window has one (REQ-WIN-6); the platform may place it differently.
fn open_root_window(
    cx: &mut App,
    options: LaunchOptions,
    shared: Shared,
    log: Arc<AppLog>,
    windows: &WindowRegistry,
) {
    let id = shared.opened.as_ref().ok().map(|o| o.window);
    let saved = shared.restore.as_ref().and_then(|l| l.geometry);
    let bounds = match saved {
        Some(g) if g.width > 0 && g.height > 0 => Bounds {
            origin: point(px(g.x as f32), px(g.y as f32)),
            size: size(px(g.width as f32), px(g.height as f32)),
        },
        _ => Bounds::centered(None, size(px(1280.), px(800.)), cx),
    };
    let window_bounds = if saved.is_some_and(|g| g.maximized) {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    };
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(window_bounds),
            ..Default::default()
        },
        move |window, cx| cx.new(|cx| RootView::new(options, shared, log, window, cx)),
    );
    match opened {
        Ok(handle) => {
            if let Some(id) = id {
                windows.borrow_mut().insert(id, handle);
            }
        }
        Err(e) => eprintln!("regolith: a window did not open: {e}"),
    }
}

/// Carry out a request from a second launch: focus the window that was chosen, or open a window for the new one.
fn handle_launch_request(
    cx: &mut App,
    request: &LaunchRequest,
    ws: &SharedWorkspace,
    windows: &WindowRegistry,
    layouts: &LayoutMap,
    options: &LaunchOptions,
    log: &Arc<AppLog>,
) {
    let outcome = ws.borrow_mut().handle_launch(request);
    match outcome {
        Ok(o) if o.focused_existing => {
            let handle = windows.borrow().get(&o.window).copied();
            if let Some(handle) = handle {
                let _ = handle.update(cx, |_, window, _| window.activate_window());
            }
        }
        Ok(o) => {
            let mut options = options.clone();
            if let Some(vault) = &request.vault {
                options.vault_root = vault.clone();
            }
            let shared = Shared {
                ws: ws.clone(),
                opened: Ok(OpenedWindow {
                    session: o.session,
                    window: o.window,
                    created_session: o.created_session,
                }),
                restore: None,
                layouts: layouts.clone(),
                windows: windows.clone(),
            };
            open_root_window(cx, options, shared, log.clone(), windows);
        }
        Err(e) => log.event(
            "error",
            &format!("a second launch could not be handled: {e:?}"),
        ),
    }
}

/// Open the window and run until it closes.
pub fn run_window(options: LaunchOptions, instance: Option<Box<dyn PrimaryInstance>>) {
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
        regolith_markdown_editor_engine::bind_keys(cx);
        let key_log = log.clone();
        // Every keystroke that reaches the app, with the action it resolved to, or none.
        cx.observe_keystrokes(move |ev, _window, _cx| {
            let k = &ev.keystroke;
            let m = &k.modifiers;
            let shown = describe_key(
                &k.key,
                m.control,
                m.alt,
                m.platform,
                m.function,
                &k.unparse(),
            );
            let action = ev.action.as_ref().map_or("no action", |a| a.name());
            key_log.event("resolved", &format!("{shown} -> {action}"));
        })
        .detach();
        cx.bind_keys([KeyBinding::new("ctrl-alt-m", CycleEditorMode, None)]);
        cx.bind_keys([KeyBinding::new("ctrl-alt-t", ToggleTheme, None)]);
        cx.bind_keys([
            KeyBinding::new("ctrl-t", NewTab, None),
            KeyBinding::new("cmd-t", NewTab, None),
            KeyBinding::new("ctrl-w", CloseTab, None),
            KeyBinding::new("cmd-w", CloseTab, None),
            KeyBinding::new("ctrl-shift-t", ReopenClosedTab, None),
            KeyBinding::new("ctrl-\\", SplitRight, None),
            KeyBinding::new("cmd-\\", SplitRight, None),
            KeyBinding::new("ctrl-shift-\\", SplitDown, None),
            KeyBinding::new("cmd-shift-\\", SplitDown, None),
            KeyBinding::new("ctrl-alt-\\", SwitchPane, None),
            KeyBinding::new("f2", RenameNote, None),
            KeyBinding::new("ctrl-o", OpenVaultHere, None),
            KeyBinding::new("cmd-o", OpenVaultHere, None),
            KeyBinding::new("ctrl-shift-o", OpenVaultNewWindow, None),
            KeyBinding::new("cmd-shift-o", OpenVaultNewWindow, None),
            KeyBinding::new("ctrl-shift-n", NewWindow, None),
            KeyBinding::new("cmd-shift-n", NewWindow, None),
            KeyBinding::new("ctrl-alt-n", MoveTabToNewWindow, None),
            KeyBinding::new("ctrl-alt-w", MoveTabToNextWindow, None),
            KeyBinding::new("cmd-shift-t", ReopenClosedTab, None),
        ]);
        cx.bind_keys([
            KeyBinding::new("ctrl-alt-c", CalloutCollapsed, None),
            KeyBinding::new("ctrl-alt-o", CalloutOpen, None),
        ]);
        cx.bind_keys([
            KeyBinding::new("ctrl-s", SaveNote, None),
            KeyBinding::new("cmd-s", SaveNote, None),
            KeyBinding::new("ctrl-alt-g", ShowLocalGraph, None),
            KeyBinding::new("cmd-alt-g", ShowLocalGraph, None),
        ]);
        // One workspace for the process; every window is a view onto a vault session in it (REQ-WIN-1, D99).
        let state_dir = crate::applog::user_settings_path()
            .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
            .unwrap_or_else(|| options.vault_root.join(".regolith"));
        let workspace = new_workspace(WorkspaceOptions {
            state_dir,
            clock: Arc::new(SystemClock),
            device: crate::applog::device_name(),
        });
        let ws: SharedWorkspace = match workspace {
            Ok(w) => Rc::new(RefCell::new(w)),
            Err(e) => {
                eprintln!("regolith: the workspace did not start: {e:?}");
                return;
            }
        };
        let windows: WindowRegistry = Rc::new(RefCell::new(std::collections::HashMap::new()));
        let layouts: LayoutMap = Rc::new(RefCell::new(std::collections::BTreeMap::new()));
        let opened = ws
            .borrow_mut()
            .open_vault(&options.vault_root, &SessionOptions::default());
        // The windows the vault had when it was last closed (REQ-WIN-6, AC-WIN-5): the first is this window.
        let saved: Vec<WindowLayout> = match &opened {
            Ok(o) => ws
                .borrow()
                .session(o.session)
                .and_then(|s| s.load_layout().ok().flatten())
                .map(|l| l.windows)
                .unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        let session = opened.as_ref().ok().map(|o| o.session);
        let mut saved = saved.into_iter();
        let first = Shared {
            ws: ws.clone(),
            opened,
            restore: saved.next(),
            layouts: layouts.clone(),
            windows: windows.clone(),
        };
        open_root_window(cx, options.clone(), first, log.clone(), &windows);
        if let Some(session) = session {
            for layout in saved {
                let Ok(window) = ws.borrow_mut().new_window(session) else {
                    continue;
                };
                let shared = Shared {
                    ws: ws.clone(),
                    opened: Ok(OpenedWindow {
                        session,
                        window,
                        created_session: false,
                    }),
                    restore: Some(layout),
                    layouts: layouts.clone(),
                    windows: windows.clone(),
                };
                open_root_window(cx, options.clone(), shared, log.clone(), &windows);
            }
        }
        // A second launch hands its request to this process (REQ-WIN-4): a new window, or the window that already
        // shows the vault is brought forward.
        if let Some(mut instance) = instance {
            let (ws, windows, layouts, options, log) = (
                ws.clone(),
                windows.clone(),
                layouts.clone(),
                options.clone(),
                log.clone(),
            );
            cx.spawn(async move |cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(250))
                        .await;
                    let requests = instance.poll_requests();
                    let any_window = cx.update(|app| {
                        for request in &requests {
                            handle_launch_request(
                                app, request, &ws, &windows, &layouts, &options, &log,
                            );
                        }
                        !app.windows().is_empty()
                    });
                    if !any_window {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.activate(true);
    });
}

/// One page of the vault as the window drew it: the PNG written, and how many different colours the frame held. A frame
/// with one colour did not draw.
#[cfg(feature = "screenshots")]
pub struct PageShot {
    /// The PNG file written.
    pub path: std::path::PathBuf,
    /// The number of different colours in the frame.
    pub colours: usize,
    /// The blocks and `[TOC]` cards the page has.
    pub cards: usize,
    /// How many of them had their output when the frame was drawn.
    pub cards_ready: usize,
    /// The cards the last frame asked for, as `kind@width`, sorted.
    pub card_list: Vec<String>,
    /// The mean brightness of the frame, 0 (black) to 255 (white): a dark window is far below a light one.
    pub average_luma: u8,
}

/// Every note of the vault, as vault-relative paths with `/` separators. Hidden folders (such as `.regolith`) are skipped.
#[cfg(feature = "screenshots")]
fn collect_notes(
    root: &std::path::Path,
    dir: &std::path::Path,
    found: &mut Vec<String>,
) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            collect_notes(root, &path, found)?;
        } else if path.extension().is_some_and(|e| e == "md")
            && let Ok(rel) = path.strip_prefix(root)
        {
            let parts: Vec<String> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            found.push(parts.join("/"));
        }
    }
    Ok(())
}

/// Open each note of the vault in a headless window, draw it and write the frame as a PNG into `out_dir`, one file
/// per note (the `/` in its path becomes `__`). No display is needed: the frames are drawn offscreen by the headless
/// renderer. The state folder is a temporary one, so the user's settings and session files are not touched.
#[cfg(feature = "screenshots")]
pub fn capture_vault_pages(
    vault_root: &std::path::Path,
    out_dir: &std::path::Path,
) -> Result<Vec<PageShot>, String> {
    capture_vault_pages_with(vault_root, out_dir, false, &[])
}

/// [`capture_vault_pages`] in a light or a dark window, and of only the notes named in `only` (their paths in the vault,
/// such as `blocks/Queries.md`) unless it is empty. A dark capture writes `<note>.dark.png`.
#[cfg(feature = "screenshots")]
pub fn capture_vault_pages_with(
    vault_root: &std::path::Path,
    out_dir: &std::path::Path,
    dark: bool,
    only: &[&str],
) -> Result<Vec<PageShot>, String> {
    let mut notes = Vec::new();
    collect_notes(vault_root, vault_root, &mut notes)
        .map_err(|e| format!("cannot list the vault: {e}"))?;
    notes.sort();
    if !only.is_empty() {
        notes.retain(|n| only.contains(&n.as_str()));
        if notes.len() != only.len() {
            return Err(format!(
                "not every note of {only:?} is in the vault: found {notes:?}"
            ));
        }
    }
    std::fs::create_dir_all(out_dir)
        .map_err(|e| format!("cannot create {}: {e}", out_dir.display()))?;

    let scratch = std::env::temp_dir().join(format!("regolith-screenshots-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch)
        .map_err(|e| format!("cannot create {}: {e}", scratch.display()))?;
    let log = Arc::new(AppLog::open(&scratch).map_err(|e| format!("cannot open the log: {e}"))?);
    let options = LaunchOptions {
        log_dir: Some(scratch.clone()),
        vault_root: vault_root.to_path_buf(),
        dark,
    };
    let workspace = new_workspace(WorkspaceOptions {
        state_dir: scratch.join("state"),
        clock: Arc::new(SystemClock),
        device: "screenshots".to_string(),
    })
    .map_err(|e| format!("the workspace did not start: {e:?}"))?;
    let ws: SharedWorkspace = Rc::new(RefCell::new(workspace));
    let opened = ws
        .borrow_mut()
        .open_vault(vault_root, &SessionOptions::default());
    let layouts: LayoutMap = Rc::new(RefCell::new(std::collections::BTreeMap::new()));
    let windows: WindowRegistry = Rc::new(RefCell::new(std::collections::HashMap::new()));
    let shared = Shared {
        ws: ws.clone(),
        opened,
        restore: None,
        layouts: layouts.clone(),
        windows: windows.clone(),
    };

    let mut headless = gpui::HeadlessAppContext::with_platform(
        gpui_platform::current_platform(true).text_system(),
        Arc::new(()),
        gpui_platform::current_headless_renderer,
    );
    let root_window = headless
        .update(move |cx| {
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: point(px(0.), px(0.)),
                        size: size(px(1280.), px(800.)),
                    })),
                    ..Default::default()
                },
                move |window, cx| cx.new(|cx| RootView::new(options, shared, log, window, cx)),
            )
        })
        .map_err(|e| format!("the window did not open: {e:#}"))?;
    let handle: gpui::AnyWindowHandle = root_window.into();

    // One frame. `update_window`, not `WindowHandle::update`: the latter leases the root view for the whole closure,
    // and drawing renders that same view, which panics ("cannot update RootView while it is already being updated").
    // `update_window` hands over the window without leasing the root.
    let draw = |headless: &mut gpui::HeadlessAppContext| -> Result<regolith_markdown_media::Raster, String> {
        let image = headless
            .update(|cx| {
                cx.update_window(handle, |_root_view, window, cx| {
                    window.draw(cx).clear(cx);
                    window.render_to_image()
                })
            })
            .map_err(|e| format!("cannot draw: {e:#}"))?
            .map_err(|e| format!("cannot draw: {e:#}"))?;
        Ok(regolith_markdown_media::Raster {
            width: image.width(),
            height: image.height(),
            rgba: image.into_raw(),
        })
    };
    // What the running window does every 50 ms: make the views of new blocks and move finished drawings into them.
    // Returns the drawings still going and the cards the last frame asked for.
    struct Tally {
        pending: usize,
        cards: usize,
        ready: usize,
        list: Vec<String>,
    }
    let tick = |headless: &mut gpui::HeadlessAppContext| -> Result<Tally, String> {
        headless
            .update(|cx| {
                root_window.update(cx, |root, _window, cx| {
                    root.tick_blocks(cx);
                    let views = root.blocks.borrow();
                    let (cards, ready) = views.card_counts();
                    Tally {
                        pending: views.pending(),
                        cards,
                        ready,
                        list: views.card_list(),
                    }
                })
            })
            .map_err(|e| format!("cannot update the blocks: {e:#}"))
    };

    let mut shots = Vec::new();
    for note in &notes {
        let vault_path = VaultPath::new(note).map_err(|e| format!("cannot use {note}: {e:?}"))?;
        headless
            .update(|cx| {
                root_window.update(cx, |root, _window, cx| root.open_note(&vault_path, cx))
            })
            .map_err(|e| format!("cannot open {note}: {e:#}"))?;
        // The first frame is the one the editor asks for the page's blocks in.
        let mut raster = draw(&mut headless).map_err(|e| format!("{note}: {e}"))?;
        let mut tally = tick(&mut headless)?;
        if tally.cards > 0 {
            // The blocks are drawn on worker threads, and gpui decodes their pictures on its executor. Wait for the
            // first (a block that takes too long reports its error at the drawing timeout), then draw twice with the
            // executor run in between: the first frame asks for the pictures, the second shows them. A frame may ask
            // for a block the earlier ones did not (another width), so go round again until nothing is pending.
            for _round in 0..3 {
                let mut waited = 0;
                while tally.pending > 0 && waited < 200 {
                    std::thread::sleep(Duration::from_millis(25));
                    waited += 1;
                    tally = tick(&mut headless)?;
                }
                headless.run_until_parked();
                draw(&mut headless).map_err(|e| format!("{note}: {e}"))?;
                headless.run_until_parked();
                raster = draw(&mut headless).map_err(|e| format!("{note}: {e}"))?;
                tally = tick(&mut headless)?;
                if tally.pending == 0 && tally.ready == tally.cards {
                    break;
                }
            }
        }
        let colours = raster
            .rgba
            .chunks_exact(4)
            .collect::<std::collections::HashSet<_>>()
            .len();
        let suffix = if dark { ".dark" } else { "" };
        let path = out_dir.join(format!("{}{suffix}.png", note.replace('/', "__")));
        let average_luma = {
            let pixels = raster.rgba.chunks_exact(4);
            let count = pixels.len().max(1) as u64;
            let sum: u64 = pixels
                .map(|p| (u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2])) / 3)
                .sum();
            (sum / count) as u8
        };
        let png = regolith_markdown_media::encode_png(&raster);
        std::fs::write(&path, png).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        shots.push(PageShot {
            path,
            colours,
            cards: tally.cards,
            cards_ready: tally.ready,
            card_list: tally.list,
            average_luma,
        });
    }
    Ok(shots)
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
