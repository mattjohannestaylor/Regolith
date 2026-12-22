//! The `app-ui` interface contract (task G0-5; REQ-CMD-2, REQ-GRPH-5, 6 and 8, REQ-PERF-1,
//! REQ-VIS-2 to REQ-VIS-7). A compiling sketch; prose and rationale are in
//! `docs/contributor/interfaces/app-ui.md`.
//!
//! `app-ui` is the shell: windows, panes, viewers, the toolbar, the graph and PDF views. It is
//! built on a toolkit that Gate 1 has not chosen yet (D1), so almost none of it can be tested at
//! Gate 0. What can be, is written here as plain functions over the models the other crates
//! provide: what the toolbar and slash menu list, what the graph scene draws and which list view
//! is equivalent to it, which GPU adapter to pick, whether a theme has the terminal-style palette,
//! and a scripted audit of the repository against the visual constraints (no Material
//! dependencies, no raster assets, no blur, shadow or gradient effects). Windows, focus, IME,
//! accessibility trees per window, scaling and everything that is drawn stay pending.

use std::path::Path;

use regolith_markdown_app_model::{Context, Keymap, PaletteItem, Registry, Rgba, Theme};
use regolith_markdown_editor_core::EditorMode;
use regolith_markdown_graph::{GraphData, NodeKind, Point, Positions};
use regolith_markdown_syntax::Alignment;
use regolith_markdown_transforms::{
    Command as TransformCommand, InlineFormat, ListKind, Move as TableMove, TableCommand,
};

// ---- toolbar, bubble and slash menu (REQ-CMD-2) ----------------------------------------------------------

/// One direct button in the single-row formatting toolbar (D192). There are no submenus: every
/// button is one click away and names a real markdown operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormatButton {
    /// The command id, also what the window logs when the button is clicked.
    pub id: &'static str,
    /// The vector icon name from `icons.rs`.
    pub icon: &'static str,
    /// The catalog key of the mouseover label.
    pub label_key: &'static str,
    /// Which group the button belongs to; the group's own label sits above its buttons.
    pub group: &'static str,
}

/// One labelled run of buttons in the formatting toolbar (D223). The label is a small, muted line
/// above the run, so the row reads as categories without a nested menu or a second toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormatGroup {
    /// The `group` value on its buttons.
    pub id: &'static str,
    /// The catalog key of the small label drawn above the run.
    pub label_key: &'static str,
}

/// The toolbar's groups, in drawing order. Every `FormatButton::group` must name one of these.
pub const FORMAT_GROUPS: &[FormatGroup] = &[
    FormatGroup {
        id: "history",
        label_key: "format.group.history",
    },
    FormatGroup {
        id: "text",
        label_key: "format.group.text",
    },
    FormatGroup {
        id: "headings",
        label_key: "format.group.headings",
    },
    FormatGroup {
        id: "lists",
        label_key: "format.group.lists",
    },
    FormatGroup {
        id: "blocks",
        label_key: "format.group.blocks",
    },
    FormatGroup {
        id: "table",
        label_key: "format.group.table",
    },
];

/// The button box in the formatting toolbar: the component set's `Md` button (D256, superseding
/// D223's 21.6 px box at the owner's request, ticket TB-2).
pub const FORMAT_BUTTON_SIZE: f32 = 26.0;
/// The vector icon inside [`FORMAT_BUTTON_SIZE`] (D256).
pub const FORMAT_ICON_SIZE: f32 = 16.0;
/// The group label: the ToolbarLabel role, 11 px, centred over its group (D256, TB-1). The named
/// anchors (D249) make the taller bar safe for the real-window scenarios.
pub const FORMAT_GROUP_LABEL_SIZE: f32 = 11.0;
/// The bar: 4 px padding, a 12 px label line, 2 px, a 26 px button, 4 px padding (D256).
pub const FORMAT_BAR_HEIGHT: f32 = 48.0;

/// Which toolbar groups move into the `»` overflow menu (D256, TB-4). `widths` are the groups in
/// drawing order with their drawn width (separators included); `bar` is the room for them. Whole
/// groups move, from the right, in the order blocks, lists, text, until the rest fits. History,
/// headings and an active table group never move. The result is in the order moved.
pub fn overflow_groups<'a>(widths: &[(&'a str, f32)], bar: f32) -> Vec<&'a str> {
    let mut total: f32 = widths.iter().map(|(_, w)| w).sum();
    let mut moved = Vec::new();
    for candidate in ["blocks", "lists", "text"] {
        if total <= bar {
            break;
        }
        if let Some((name, w)) = widths.iter().find(|(n, _)| *n == candidate) {
            total -= w;
            moved.push(*name);
        }
    }
    moved
}

/// The groups in the order they are drawn.
pub fn format_groups() -> &'static [FormatGroup] {
    FORMAT_GROUPS
}

/// The compact formatting row: dozens of icon buttons in a fixed order, never a nested menu.
pub const FORMAT_BUTTONS: &[FormatButton] = &[
    FormatButton {
        id: "format.undo",
        icon: "undo",
        label_key: "format.undo",
        group: "history",
    },
    FormatButton {
        id: "format.redo",
        icon: "redo",
        label_key: "format.redo",
        group: "history",
    },
    FormatButton {
        id: "format.clear",
        icon: "clear",
        label_key: "format.clear",
        group: "history",
    },
    FormatButton {
        id: "format.bold",
        icon: "bold",
        label_key: "format.bold",
        group: "text",
    },
    FormatButton {
        id: "format.italic",
        icon: "italic",
        label_key: "format.italic",
        group: "text",
    },
    FormatButton {
        id: "format.strike",
        icon: "strike",
        label_key: "format.strike",
        group: "text",
    },
    FormatButton {
        id: "format.underline",
        icon: "underline",
        label_key: "format.underline",
        group: "text",
    },
    FormatButton {
        id: "format.highlight",
        icon: "highlight",
        label_key: "format.highlight",
        group: "text",
    },
    FormatButton {
        id: "format.code",
        icon: "code",
        label_key: "format.code",
        group: "text",
    },
    FormatButton {
        id: "format.math",
        icon: "math",
        label_key: "format.math",
        group: "text",
    },
    FormatButton {
        id: "format.link",
        icon: "link",
        label_key: "format.link",
        group: "text",
    },
    FormatButton {
        id: "format.wikilink",
        icon: "wikilink",
        label_key: "format.wikilink",
        group: "text",
    },
    FormatButton {
        id: "format.image",
        icon: "image",
        label_key: "format.image",
        group: "text",
    },
    FormatButton {
        id: "format.footnote",
        icon: "footnote",
        label_key: "format.footnote",
        group: "text",
    },
    FormatButton {
        id: "format.paragraph",
        icon: "paragraph",
        label_key: "format.paragraph",
        group: "headings",
    },
    FormatButton {
        id: "format.h1",
        icon: "heading-1",
        label_key: "format.h1",
        group: "headings",
    },
    FormatButton {
        id: "format.h2",
        icon: "heading-2",
        label_key: "format.h2",
        group: "headings",
    },
    FormatButton {
        id: "format.h3",
        icon: "heading-3",
        label_key: "format.h3",
        group: "headings",
    },
    FormatButton {
        id: "format.h4",
        icon: "heading-4",
        label_key: "format.h4",
        group: "headings",
    },
    FormatButton {
        id: "format.h5",
        icon: "heading-5",
        label_key: "format.h5",
        group: "headings",
    },
    FormatButton {
        id: "format.h6",
        icon: "heading-6",
        label_key: "format.h6",
        group: "headings",
    },
    FormatButton {
        id: "format.bullet",
        icon: "bullet",
        label_key: "format.bullet",
        group: "lists",
    },
    FormatButton {
        id: "format.numbered",
        icon: "numbered",
        label_key: "format.numbered",
        group: "lists",
    },
    FormatButton {
        id: "format.task",
        icon: "task",
        label_key: "format.task",
        group: "lists",
    },
    FormatButton {
        id: "format.quote",
        icon: "quote",
        label_key: "format.quote",
        group: "lists",
    },
    FormatButton {
        id: "format.callout",
        icon: "callout",
        label_key: "format.callout",
        group: "lists",
    },
    FormatButton {
        id: "format.indent",
        icon: "indent",
        label_key: "format.indent",
        group: "lists",
    },
    FormatButton {
        id: "format.outdent",
        icon: "outdent",
        label_key: "format.outdent",
        group: "lists",
    },
    FormatButton {
        id: "format.fence",
        icon: "fence",
        label_key: "format.fence",
        group: "blocks",
    },
    FormatButton {
        id: "format.math_block",
        icon: "math-block",
        label_key: "format.math_block",
        group: "blocks",
    },
    FormatButton {
        id: "format.divider",
        icon: "divider",
        label_key: "format.divider",
        group: "blocks",
    },
    FormatButton {
        id: "format.table",
        icon: "table",
        label_key: "format.table",
        group: "blocks",
    },
    FormatButton {
        id: "format.convert_table",
        icon: "convert-table",
        label_key: "format.convert_table",
        group: "blocks",
    },
    FormatButton {
        id: "block.chart",
        icon: "chart",
        label_key: "block.chart",
        group: "blocks",
    },
    FormatButton {
        id: "block.query",
        icon: "query",
        label_key: "block.query",
        group: "blocks",
    },
    FormatButton {
        id: "block.svg",
        icon: "vector",
        label_key: "block.svg",
        group: "blocks",
    },
    FormatButton {
        id: "block.html",
        icon: "html",
        label_key: "block.html",
        group: "blocks",
    },
    FormatButton {
        id: "format.date",
        icon: "date",
        label_key: "format.date",
        group: "blocks",
    },
    FormatButton {
        id: "format.formula",
        icon: "formula",
        label_key: "format.formula",
        group: "blocks",
    },
    FormatButton {
        id: "format.table_row_above",
        icon: "row-above",
        label_key: "format.table_row_above",
        group: "table",
    },
    FormatButton {
        id: "format.table_row_below",
        icon: "row-below",
        label_key: "format.table_row_below",
        group: "table",
    },
    FormatButton {
        id: "format.table_col_left",
        icon: "col-left",
        label_key: "format.table_col_left",
        group: "table",
    },
    FormatButton {
        id: "format.table_col_right",
        icon: "col-right",
        label_key: "format.table_col_right",
        group: "table",
    },
    FormatButton {
        id: "format.table_delete_row",
        icon: "delete-row",
        label_key: "format.table_delete_row",
        group: "table",
    },
    FormatButton {
        id: "format.table_delete_col",
        icon: "delete-col",
        label_key: "format.table_delete_col",
        group: "table",
    },
    FormatButton {
        id: "format.table_move_row_up",
        icon: "move-row-up",
        label_key: "format.table_move_row_up",
        group: "table",
    },
    FormatButton {
        id: "format.table_move_row_down",
        icon: "move-row-down",
        label_key: "format.table_move_row_down",
        group: "table",
    },
    FormatButton {
        id: "format.table_move_col_left",
        icon: "move-col-left",
        label_key: "format.table_move_col_left",
        group: "table",
    },
    FormatButton {
        id: "format.table_move_col_right",
        icon: "move-col-right",
        label_key: "format.table_move_col_right",
        group: "table",
    },
    FormatButton {
        id: "format.table_align_none",
        icon: "align-none",
        label_key: "format.table_align_none",
        group: "table",
    },
    FormatButton {
        id: "format.table_align_left",
        icon: "align-left",
        label_key: "format.table_align_left",
        group: "table",
    },
    FormatButton {
        id: "format.table_align_center",
        icon: "align-center",
        label_key: "format.table_align_center",
        group: "table",
    },
    FormatButton {
        id: "format.table_align_right",
        icon: "align-right",
        label_key: "format.table_align_right",
        group: "table",
    },
    FormatButton {
        id: "format.table_sort_asc",
        icon: "sort-asc",
        label_key: "format.table_sort_asc",
        group: "table",
    },
    FormatButton {
        id: "format.table_sort_desc",
        icon: "sort-desc",
        label_key: "format.table_sort_desc",
        group: "table",
    },
    FormatButton {
        id: "format.table_format",
        icon: "table-format",
        label_key: "format.table_format",
        group: "table",
    },
];

/// The buttons in the order they are drawn.
pub fn format_buttons() -> &'static [FormatButton] {
    FORMAT_BUTTONS
}

/// The pure markdown operation behind a button. `None` means the window handles it locally (undo,
/// redo, underline, an inserted block or the current date).
pub fn format_button_command(id: &str) -> Option<TransformCommand> {
    Some(match id {
        "format.clear" => TransformCommand::ClearFormatting,
        "format.bold" => TransformCommand::Format(InlineFormat::Bold),
        "format.italic" => TransformCommand::Format(InlineFormat::Italic),
        "format.strike" => TransformCommand::Format(InlineFormat::Strikethrough),
        "format.highlight" => TransformCommand::Format(InlineFormat::Highlight),
        "format.code" => TransformCommand::Format(InlineFormat::InlineCode),
        "format.fence" => TransformCommand::CodeBlock { language: None },
        "format.math" => TransformCommand::Math { block: false },
        "format.math_block" => TransformCommand::Math { block: true },
        "format.link" => TransformCommand::Link,
        "format.wikilink" => TransformCommand::Wikilink,
        "format.image" => TransformCommand::Image,
        "format.footnote" => TransformCommand::Footnote,
        "format.h1" => TransformCommand::Heading(Some(1)),
        "format.h2" => TransformCommand::Heading(Some(2)),
        "format.h3" => TransformCommand::Heading(Some(3)),
        "format.h4" => TransformCommand::Heading(Some(4)),
        "format.h5" => TransformCommand::Heading(Some(5)),
        "format.h6" => TransformCommand::Heading(Some(6)),
        "format.paragraph" => TransformCommand::Heading(None),
        "format.bullet" => TransformCommand::List(ListKind::Bullet),
        "format.numbered" => TransformCommand::List(ListKind::Numbered),
        "format.task" => TransformCommand::List(ListKind::Task),
        "format.quote" => TransformCommand::Quote,
        "format.callout" => TransformCommand::Callout {
            callout_type: "NOTE".to_string(),
        },
        "format.divider" => TransformCommand::HorizontalRule,
        "format.indent" => TransformCommand::Indent,
        "format.outdent" => TransformCommand::Outdent,
        "format.table" => TransformCommand::InsertTable {
            rows: 2,
            columns: 3,
        },
        "format.table_row_above" => {
            TransformCommand::Table(TableCommand::InsertRow { below: false })
        }
        "format.table_row_below" => {
            TransformCommand::Table(TableCommand::InsertRow { below: true })
        }
        "format.table_col_left" => {
            TransformCommand::Table(TableCommand::InsertColumn { right: false })
        }
        "format.table_col_right" => {
            TransformCommand::Table(TableCommand::InsertColumn { right: true })
        }
        "format.table_delete_row" => TransformCommand::Table(TableCommand::DeleteRow),
        "format.table_delete_col" => TransformCommand::Table(TableCommand::DeleteColumn),
        "format.convert_table" => TransformCommand::ConvertToTable,
        "format.table_move_row_up" => {
            TransformCommand::Table(TableCommand::MoveRow(TableMove::Backward))
        }
        "format.table_move_row_down" => {
            TransformCommand::Table(TableCommand::MoveRow(TableMove::Forward))
        }
        "format.table_move_col_left" => {
            TransformCommand::Table(TableCommand::MoveColumn(TableMove::Backward))
        }
        "format.table_move_col_right" => {
            TransformCommand::Table(TableCommand::MoveColumn(TableMove::Forward))
        }
        "format.table_align_none" => TransformCommand::Table(TableCommand::Align(Alignment::None)),
        "format.table_align_left" => TransformCommand::Table(TableCommand::Align(Alignment::Left)),
        "format.table_align_center" => {
            TransformCommand::Table(TableCommand::Align(Alignment::Center))
        }
        "format.table_align_right" => {
            TransformCommand::Table(TableCommand::Align(Alignment::Right))
        }
        "format.table_sort_asc" => {
            TransformCommand::Table(TableCommand::SortByColumn { descending: false })
        }
        "format.table_sort_desc" => {
            TransformCommand::Table(TableCommand::SortByColumn { descending: true })
        }
        "format.table_format" => TransformCommand::Table(TableCommand::Format),
        _ => return None,
    })
}

/// The configurable fixed toolbar: command ids in order, and `"|"` for a separator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolbarConfig {
    /// The items.
    pub items: Vec<String>,
}

/// One toolbar entry as the shell draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolbarItem {
    /// A command button.
    Command {
        /// The command id.
        id: String,
        /// Its label.
        label: String,
        /// Its shortcut as text, from the keymap.
        shortcut: Option<String>,
        /// Whether it can be used now.
        enabled: bool,
    },
    /// A separator.
    Separator,
}

/// What the toolbar shows for `config` now: every configured command that exists, in order, with
/// its shortcut and whether it is enabled in `ctx`. Unknown ids are left out `[A]`. Consecutive,
/// leading and trailing separators are collapsed so the toolbar never starts, ends or doubles one.
pub fn toolbar_items(
    config: &ToolbarConfig,
    registry: &dyn Registry,
    keymap: &dyn Keymap,
    ctx: &Context,
) -> Vec<ToolbarItem> {
    crate::shell::toolbar(config, registry, keymap, ctx)
}

/// Whether the floating bubble shows: there is a selection, the pointer is no longer dragging it,
/// and the mode is not Reading (nothing can be formatted there). Pure.
pub fn bubble_visible(selection_is_empty: bool, mode: EditorMode, pointer_down: bool) -> bool {
    crate::shell::bubble(selection_is_empty, mode, pointer_down)
}

/// The slash menu for what was typed after `/`: enabled block-insertion commands (ids starting with
/// `block.` `[A]`) whose label contains the query, ignoring case, sorted by label, each with its
/// shortcut.
pub fn slash_items(
    query: &str,
    registry: &dyn Registry,
    keymap: &dyn Keymap,
    ctx: &Context,
) -> Vec<PaletteItem> {
    crate::shell::slash(query, registry, keymap, ctx)
}

// ---- insert commands for rich blocks (REQ-BLK-16) ----------------------------------------------------

/// The `Insert block` commands, one per kind of rich block (6.18.3, REQ-BLK-16): ids start with
/// `block.` so the slash menu lists them, and each is enabled everywhere a block can be written.
/// The labels are what the slash menu filters on.
pub fn block_insert_commands() -> Vec<regolith_markdown_app_model::CommandSpec> {
    [
        ("block.chart", "Chart"),
        ("block.query", "Query"),
        ("block.svg", "SVG drawing"),
        ("block.html", "HTML block"),
    ]
    .iter()
    .map(|(id, label)| regolith_markdown_app_model::CommandSpec {
        id: (*id).to_string(),
        label: (*label).to_string(),
        default_binding: None,
        enabled_when: regolith_markdown_app_model::EnabledWhen {
            requires: vec![],
            excludes: vec![],
        },
    })
    .collect()
}

/// The text an insert command puts at the caret: a fenced block holding a small valid starter, or
/// `None` for a command that is not a block insert. The text is the same as the starters of the
/// `blocks` crate, so what the menu inserts always renders.
pub fn block_insert_text(command_id: &str) -> Option<String> {
    let kind = match command_id {
        "block.chart" => "rg-chart",
        "block.query" => "rg-query",
        "block.svg" => "rg-svg",
        "block.html" => "rg-html",
        _ => return None,
    };
    regolith_markdown_blocks::starter_block(kind)
}

// ---- the graph view (REQ-GRPH-5, 6, 8) -------------------------------------------------------------------

/// A filled circle.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneCircle {
    /// The node.
    pub id: String,
    /// Its centre in layout units.
    pub center: Point,
    /// Its radius.
    pub radius: f32,
    /// Its fill, a color of the theme.
    pub fill: Rgba,
}

/// A straight line between two nodes.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneLine {
    /// One end.
    pub from: Point,
    /// The other end.
    pub to: Point,
    /// Its color, a color of the theme.
    pub color: Rgba,
}

/// A text label.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneLabel {
    /// Anchor, the node's centre.
    pub at: Point,
    /// The text.
    pub text: String,
    /// Its color, a color of the theme.
    pub color: Rgba,
}

/// What the graph view draws: lines, then circles, then labels, and nothing else (HC-9: no images,
/// no effects).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct GraphScene {
    /// Edges, drawn first.
    pub lines: Vec<SceneLine>,
    /// Nodes.
    pub circles: Vec<SceneCircle>,
    /// Labels, drawn last.
    pub labels: Vec<SceneLabel>,
}

/// A node's radius from its degree: `4 + 1.5 * sqrt(degree)` `[A]`. Pure.
pub fn node_radius(degree: usize) -> f32 {
    crate::shell::radius(degree)
}

/// Build the scene (REQ-GRPH-5): a circle per node that has a position, a line per edge whose ends
/// both have one, a label per node. Colors come only from `theme`'s tokens: notes `text`,
/// attachments `text-muted`, tags `link`, ghosts `border`, lines `border`; the active note is
/// `accent`. With a hovered node (REQ-GRPH-6) its edges are `accent`, its neighbors keep their
/// color, and every other node and edge is drawn `border` so the neighborhood stands out `[A]`.
pub fn graph_scene(
    data: &GraphData,
    positions: &Positions,
    theme: &Theme,
    hovered: Option<&str>,
    active: Option<&str>,
) -> GraphScene {
    crate::shell::scene(data, positions, theme, hovered, active)
}

/// One row of the list view that stands in for the graph (REQ-GRPH-8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphListRow {
    /// The node id.
    pub id: String,
    /// Its label.
    pub label: String,
    /// What it is.
    pub kind: NodeKind,
    /// Edges in plus out.
    pub degree: usize,
    /// Ids of the nodes one edge away, either direction, sorted, without duplicates.
    pub neighbors: Vec<String>,
}

/// The list view of the same filtered data (REQ-GRPH-8): one row per node, most connected first,
/// then by label, then by id. Edges to unknown nodes are ignored. Pure.
pub fn graph_list_view(data: &GraphData) -> Vec<GraphListRow> {
    crate::shell::list_view(data)
}

// ---- GPU adapter (REQ-PERF-1) -------------------------------------------------------------------------------

/// The kind of a graphics adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdapterKind {
    /// Integrated into the processor: low power.
    Integrated,
    /// A separate card.
    Discrete,
    /// A virtual adapter, as in a virtual machine.
    Virtual,
    /// Software rendering.
    Cpu,
    /// Unknown.
    Other,
}

/// An adapter found by the graphics layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterInfo {
    /// The name.
    pub name: String,
    /// The kind.
    pub kind: AdapterKind,
}

/// Choose the adapter: the low-power one (REQ-PERF-1). Order of preference: integrated, discrete,
/// virtual, other, software; the first of the best kind wins. The index into `adapters`, `None` if
/// the list is empty. Pure.
pub fn choose_adapter(adapters: &[AdapterInfo]) -> Option<usize> {
    crate::shell::adapter(adapters)
}

// ---- the terminal-style palette and the visual audit (REQ-VIS-2 to 7) -----------------------------------

/// The color tokens a terminal-style theme adds to the required ones (REQ-VIS-5): `cursor` and
/// `ansi-0` to `ansi-15`. What is missing from `theme`, as token names, in that order. Pure.
pub fn missing_palette_tokens(theme: &Theme) -> Vec<String> {
    crate::shell::missing_tokens(theme)
}

/// A breach of a visual constraint found by the audit.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Violation {
    /// The rule: `REQ-VIS-2` (Material or ripple, elevation and ink effects), `REQ-VIS-4` (a raster
    /// asset where graphics must be vector) or `REQ-VIS-6` (blur, backdrop, shadow or gradient).
    pub rule: String,
    /// The path, relative to the audited root, with `/` separators.
    pub path: String,
    /// What was found.
    pub detail: String,
}

/// Audit a source tree. Looks in the application crates (`crates/app-ui`, `crates/editor-ui`,
/// `crates/app`) and the top-level `assets/` folder, never in `tests/`, `target/` or `docs/`:
/// `REQ-VIS-2`: a `Cargo.toml` that names a dependency containing `material`, or a Rust source line
/// that is not a comment and mentions `ripple`, `elevation` or `ink_effect`, ignoring case; `REQ-VIS-4`: a file with
/// a raster extension (png, jpg, jpeg, gif, bmp, webp, ico, icns); `REQ-VIS-6`: a Rust source line
/// that is not a comment and mentions `blur`, `backdrop`, `drop_shadow`, `box_shadow` or `gradient`,
/// ignoring case. Sorted by (rule, path, detail). Reads files; writes nothing.
pub fn audit_visual_constraints(root: &Path) -> Vec<Violation> {
    crate::shell::audit(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_toolbar_config_is_a_list_of_ids() {
        let c = ToolbarConfig {
            items: vec!["format.bold".to_string(), "|".to_string()],
        };
        assert_eq!(c.items.len(), 2);
    }

    #[test]
    fn violations_sort_by_rule_then_path() {
        let a = Violation {
            rule: "REQ-VIS-2".to_string(),
            path: "b".to_string(),
            detail: String::new(),
        };
        let b = Violation {
            rule: "REQ-VIS-4".to_string(),
            path: "a".to_string(),
            detail: String::new(),
        };
        assert!(a < b);
    }
}
