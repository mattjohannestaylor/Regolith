//! The `app-ui` interface contract (task G0-5; REQ-CMD-2, REQ-GRPH-5, 6 and 8, REQ-PERF-1,
//! REQ-VIS-2 to REQ-VIS-7). A compiling sketch; prose and rationale are in
//! `docs/code_documentation/interfaces/app-ui.md`.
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

/// One direct button in the fixed-height, two-row, mode-aware formatting toolbar (D192, owner
/// 2026-12-29; wrapped flow 2026-12-30). There are no submenus: every button is one click away
/// and names a real markdown operation.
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

/// One labelled run of buttons in the two-row, mode-aware formatting toolbar (D223). The label
/// is a small, muted line above the run, so the rows read as categories without a nested menu.
/// A group split across the row break repeats its label on both parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormatGroup {
    /// The `group` value on its buttons.
    pub id: &'static str,
    /// The catalog key of the small label drawn above the run.
    pub label_key: &'static str,
}

/// The Markdown formatting groups, in drawing order. The universal groups [`FORMAT_UNIVERSAL_GROUPS`]
/// (`history` and `text`) come first in every mode, followed by the divider and the mode's groups;
/// Markdown's per-mode groups are [`FORMAT_MARKDOWN_GROUPS`]. Every `FormatButton::group` must name
/// one of these.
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
        id: "insert",
        label_key: "format.group.insert",
    },
    FormatGroup {
        id: "table",
        label_key: "format.group.table",
    },
];

/// The universal formatting-bar groups, in drawing order: shared/basic commands, the same controls
/// in every mode and always the first section of the wrapped toolbar flow. In Markdown they run on
/// the note; in the other modes an equivalent is routed where one exists (undo/redo) and the rest
/// are disabled with a catalog reason.
pub const FORMAT_UNIVERSAL_GROUPS: &[&str] = &["history", "text"];
/// The Markdown-mode groups after the universal section and its divider: headings, lists, blocks,
/// insert and table. Non-Markdown modes use their own groups from [`mode_toolbar_groups`].
pub const FORMAT_MARKDOWN_GROUPS: &[&str] = &["headings", "lists", "blocks", "insert", "table"];

/// Which mode's per-mode toolbar section is showing after the universal groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarMode {
    /// Note or loose Markdown editing: the per-mode section is the Markdown groups.
    Markdown,
    /// The PDF viewer and editor.
    Pdf,
    /// The native Mermaid editor.
    Mermaid,
    /// The native Excalidraw editor.
    Excalidraw,
    /// The rendered or source Base view.
    Base,
    /// The native draw.io editor.
    Drawio,
    /// A `.canvas` board.
    Canvas,
}

impl ToolbarMode {
    /// Every mode with a shared two-row wrapped toolbar, in menu order.
    pub const ALL: [ToolbarMode; 7] = [
        Self::Markdown,
        Self::Pdf,
        Self::Mermaid,
        Self::Excalidraw,
        Self::Base,
        Self::Drawio,
        Self::Canvas,
    ];

    /// Whether the per-mode section is the Markdown group set.
    pub fn is_markdown(self) -> bool {
        matches!(self, Self::Markdown)
    }

    /// Whether undo and redo route to this mode's own history (instead of being disabled).
    pub fn routes_undo_redo(self) -> bool {
        matches!(
            self,
            Self::Mermaid | Self::Excalidraw | Self::Base | Self::Drawio | Self::Canvas
        )
    }

    /// The catalog key explaining why a universal-section button is disabled in this mode, or
    /// `None` when the button runs (in Markdown or through the mode's equivalent).
    pub fn universal_unavailable_reason(self, id: &str) -> Option<&'static str> {
        if self.is_markdown() {
            return None;
        }
        if matches!(id, "format.undo" | "format.redo") {
            return if self.routes_undo_redo() {
                None
            } else {
                Some("format.unavailable.no_history")
            };
        }
        Some("format.unavailable.mode")
    }
}

/// One group of a non-Markdown mode's per-mode toolbar section in the fixed-height, two-row
/// formatting bar: its catalog label and the controls (id, catalog label key) it carries. Static
/// controls only; dynamic page/tab entries are added by the pane builder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModeToolbarGroupSpec {
    /// Stable group id for tests and row membership.
    pub id: &'static str,
    /// Catalog key of the label above the group.
    pub label_key: &'static str,
    /// Direct controls, each `(control id, catalog label key)` in drawing order.
    pub controls: &'static [(&'static str, &'static str)],
}

const PDF_VIEW_PAGE: &[(&str, &str)] = &[
    ("pdf-page-previous", "pdf.page_previous"),
    ("pdf-page-next", "pdf.page_next"),
];
const PDF_ZOOM: &[(&str, &str)] = &[
    ("pdf-zoom-out", "pdf.zoom_out"),
    ("pdf-zoom-in", "pdf.zoom_in"),
    ("pdf-fit-width", "pdf.fit_width"),
    ("pdf-fit-page", "pdf.fit_page"),
];
const PDF_DOCUMENT: &[(&str, &str)] = &[
    ("pdf-find", "pdf.find"),
    ("pdf-highlight", "pdf.highlight"),
    ("pdf-outline", "pdf.outline"),
    ("pdf-rotate-page", "pdf.rotate_page"),
    ("pdf-save-copy", "pdf.save_copy"),
    ("pdf-close", "pdf.close"),
];
const PDF_EDIT_PAGE: &[(&str, &str)] = &[
    ("pdf-edit-DeletePage", "pdf.delete_page"),
    ("pdf-tool-Page-more", "pdf.more_tools"),
];
const PDF_MARKUP: &[(&str, &str)] = &[
    ("pdf-edit-AddHighlight", "pdf.add_highlight"),
    ("pdf-tool-Markup-more", "pdf.more_tools"),
];
const PDF_OBJECTS: &[(&str, &str)] = &[
    ("pdf-edit-Flatten", "pdf.flatten"),
    ("pdf-tool-Objects-more", "pdf.more_tools"),
];
const PDF_FORM: &[(&str, &str)] = &[("pdf-edit-FormFields", "pdf.form_fields")];

const PDF_MODEL_GROUPS: &[ModeToolbarGroupSpec] = &[
    ModeToolbarGroupSpec {
        id: "pdf.page_view",
        label_key: "pdf.group_page",
        controls: PDF_VIEW_PAGE,
    },
    ModeToolbarGroupSpec {
        id: "pdf.zoom",
        label_key: "pdf.group_zoom",
        controls: PDF_ZOOM,
    },
    ModeToolbarGroupSpec {
        id: "pdf.document",
        label_key: "pdf.group_document",
        controls: PDF_DOCUMENT,
    },
    ModeToolbarGroupSpec {
        id: "pdf.edit_page",
        label_key: "pdf.page_group",
        controls: PDF_EDIT_PAGE,
    },
    ModeToolbarGroupSpec {
        id: "pdf.markup",
        label_key: "pdf.markup_group",
        controls: PDF_MARKUP,
    },
    ModeToolbarGroupSpec {
        id: "pdf.objects",
        label_key: "pdf.objects_group",
        controls: PDF_OBJECTS,
    },
    ModeToolbarGroupSpec {
        id: "pdf.form",
        label_key: "pdf.form_group",
        controls: PDF_FORM,
    },
];

const MERMAID_CONTROLS: &[(&str, &str)] = &[
    ("diagram-export-svg", "diagram.export_svg"),
    ("diagram-export-png", "diagram.export_png"),
    ("diagram-add-node", "diagram.add_node"),
    ("diagram-add-edge", "diagram.add_edge"),
    ("diagram-delete-node", "diagram.delete_node"),
    ("diagram-direction", "diagram.direction_lr"),
    ("diagram-source", "diagram.edit_source"),
    ("diagram-properties", "diagram.properties"),
];
const MERMAID_MODEL_GROUPS: &[ModeToolbarGroupSpec] = &[ModeToolbarGroupSpec {
    id: "diagram.mermaid",
    label_key: "toolbar.group.diagram",
    controls: MERMAID_CONTROLS,
}];

const EXCALIDRAW_CONTROLS: &[(&str, &str)] = &[
    ("diagram-export-svg", "diagram.export_svg"),
    ("diagram-export-png", "diagram.export_png"),
    ("diagram-save-scene", "diagram.save_scene"),
];
const EXCALIDRAW_MODEL_GROUPS: &[ModeToolbarGroupSpec] = &[ModeToolbarGroupSpec {
    id: "diagram.excalidraw",
    label_key: "toolbar.group.excalidraw",
    controls: EXCALIDRAW_CONTROLS,
}];

const BASE_CONTROLS: &[(&str, &str)] = &[
    ("base-save", "base.save"),
    ("base-mode", "base.toggle_source"),
    ("base-search", "base.search"),
    ("base-filter", "base.filter"),
    ("base-sort", "base.sort"),
    ("base-group", "base.group"),
    ("base-summary", "base.summary"),
    ("base-view-type", "base.view_type"),
    ("base-add-view", "base.add_view"),
    ("base-row-height", "base.row_height"),
    ("base-markers", "base.markers"),
    ("base-image-fit", "base.image_fit"),
    ("base-copy", "base.copy"),
    ("base-export", "base.export_csv"),
    ("base-new-note", "base.new_note"),
    ("base-edit-cell", "base.edit_cell"),
    ("base-toggle-checkbox", "base.toggle_checkbox"),
    ("base-kanban-next", "base.move_card"),
];
const BASE_MODEL_GROUPS: &[ModeToolbarGroupSpec] = &[ModeToolbarGroupSpec {
    id: "base.controls",
    label_key: "toolbar.group.base",
    controls: BASE_CONTROLS,
}];

const DRAWIO_FILE: &[(&str, &str)] = &[
    ("drawio-export-svg", "drawio.export_svg"),
    ("drawio-export-png", "drawio.export_png"),
    ("drawio-save", "drawio.save"),
];
const DRAWIO_EDIT: &[(&str, &str)] = &[
    ("drawio-add-shape", "drawio.add_shape"),
    ("drawio-add-edge", "drawio.add_edge"),
    ("drawio-delete", "drawio.delete"),
    ("drawio-group", "drawio.group"),
    ("drawio-ungroup", "drawio.ungroup"),
    ("drawio-front", "drawio.front"),
    ("drawio-back", "drawio.back"),
    ("drawio-style", "drawio.style"),
];
const DRAWIO_VIEW: &[(&str, &str)] = &[
    ("drawio-zoom-out", "drawio.zoom_out"),
    ("drawio-zoom-in", "drawio.zoom_in"),
    ("drawio-zoom-fit", "drawio.zoom_fit"),
];
const DRAWIO_PAGES: &[(&str, &str)] = &[
    ("drawio-page-add", "drawio.page_add"),
    ("drawio-page-rename", "drawio.page_rename"),
    ("drawio-page-delete", "drawio.page_delete"),
    ("drawio-page-duplicate", "drawio.page_duplicate"),
];
const DRAWIO_MODEL_GROUPS: &[ModeToolbarGroupSpec] = &[
    ModeToolbarGroupSpec {
        id: "drawio.file",
        label_key: "toolbar.group.file",
        controls: DRAWIO_FILE,
    },
    ModeToolbarGroupSpec {
        id: "drawio.edit",
        label_key: "toolbar.group.edit",
        controls: DRAWIO_EDIT,
    },
    ModeToolbarGroupSpec {
        id: "drawio.view",
        label_key: "toolbar.group.view",
        controls: DRAWIO_VIEW,
    },
    ModeToolbarGroupSpec {
        id: "drawio.pages",
        label_key: "toolbar.group.pages",
        controls: DRAWIO_PAGES,
    },
];

const CANVAS_ADD: &[(&str, &str)] = &[
    ("canvas-add", "canvas.add_card"),
    ("canvas-add-file", "canvas.add_file_card"),
    ("canvas-add-link", "canvas.add_link_card"),
    ("canvas-add-group", "canvas.add_group"),
];
const CANVAS_EDIT: &[(&str, &str)] = &[
    ("canvas-link", "canvas.link"),
    ("canvas-delete", "canvas.delete_card"),
    ("canvas-set-node-colour", "canvas.node_colour_action"),
    ("canvas-bring-front", "canvas.bring_to_front"),
    ("canvas-send-back", "canvas.send_to_back"),
];
const CANVAS_GROUP: &[(&str, &str)] = &[
    ("canvas-group-background", "canvas.group_background"),
    (
        "canvas-group-background-cover",
        "canvas.group_background_cover",
    ),
    (
        "canvas-group-background-ratio",
        "canvas.group_background_ratio",
    ),
    (
        "canvas-group-background-repeat",
        "canvas.group_background_repeat",
    ),
    (
        "canvas-group-background-clear",
        "canvas.group_background_clear",
    ),
];
const CANVAS_VIEW: &[(&str, &str)] = &[
    ("canvas-zoom-out", "canvas.zoom_out"),
    ("canvas-zoom-in", "canvas.zoom_in"),
    ("canvas-zoom-fit", "canvas.zoom_fit"),
];
const CANVAS_FILE: &[(&str, &str)] = &[("canvas-export-png", "canvas.export_png")];
const CANVAS_MODEL_GROUPS: &[ModeToolbarGroupSpec] = &[
    ModeToolbarGroupSpec {
        id: "canvas.add",
        label_key: "toolbar.group.canvas_add",
        controls: CANVAS_ADD,
    },
    ModeToolbarGroupSpec {
        id: "canvas.edit",
        label_key: "toolbar.group.canvas_edit",
        controls: CANVAS_EDIT,
    },
    ModeToolbarGroupSpec {
        id: "canvas.group",
        label_key: "toolbar.group.canvas_group",
        controls: CANVAS_GROUP,
    },
    ModeToolbarGroupSpec {
        id: "canvas.view",
        label_key: "toolbar.group.canvas_view",
        controls: CANVAS_VIEW,
    },
    ModeToolbarGroupSpec {
        id: "canvas.file",
        label_key: "toolbar.group.canvas_file",
        controls: CANVAS_FILE,
    },
];

/// The groups of a mode's per-mode toolbar section, in drawing order. These follow the universal
/// groups and the divider in the wrapped flow. Markdown has none here (its per-mode groups are
/// [`FORMAT_MARKDOWN_GROUPS`]).
pub fn mode_toolbar_groups(mode: ToolbarMode) -> &'static [ModeToolbarGroupSpec] {
    match mode {
        ToolbarMode::Markdown => &[],
        ToolbarMode::Pdf => PDF_MODEL_GROUPS,
        ToolbarMode::Mermaid => MERMAID_MODEL_GROUPS,
        ToolbarMode::Excalidraw => EXCALIDRAW_MODEL_GROUPS,
        ToolbarMode::Base => BASE_MODEL_GROUPS,
        ToolbarMode::Drawio => DRAWIO_MODEL_GROUPS,
        ToolbarMode::Canvas => CANVAS_MODEL_GROUPS,
    }
}

/// Universal-section group ids, in drawing order.
pub fn format_universal_groups() -> &'static [&'static str] {
    FORMAT_UNIVERSAL_GROUPS
}

/// Per-mode group ids for `mode`, in drawing order (after the universal section). Markdown returns
/// [`FORMAT_MARKDOWN_GROUPS`]; the other modes return the ids of [`mode_toolbar_groups`].
pub fn format_mode_groups(mode: ToolbarMode) -> Vec<&'static str> {
    if mode.is_markdown() {
        FORMAT_MARKDOWN_GROUPS.to_vec()
    } else {
        mode_toolbar_groups(mode)
            .iter()
            .map(|group| group.id)
            .collect()
    }
}

/// The button box in the fixed-height, two-row, mode-aware formatting bar: a quarter over the 26 px
/// it was (owner, 2026-12-25; D256 before). On the formatting rows a button is at least this wide
/// and grows with the window.
pub const FORMAT_BUTTON_SIZE: f32 = 32.5;
/// The vector icon inside [`FORMAT_BUTTON_SIZE`]: a quarter over 16 px.
pub const FORMAT_ICON_SIZE: f32 = 20.0;
/// How narrow a control of the wrapped formatting bar may get before a whole per-mode group leaves
/// the flow for the overflow menu. Below this a control would no longer be a comfortable click
/// target. The universal groups (`history`, `text`) never overflow.
pub const FORMAT_BUTTON_MIN: f32 = 20.0;
/// The buttons of the canvas card editor's formatting row, whose panel is only 400 px wide.
pub const CARD_FORMAT_BUTTON_SIZE: f32 = 26.0;
/// The card editor's row: 4 px padding, a label line, 2 px, a 26 px button, 4 px padding (D256).
pub const CARD_FORMAT_BAR_HEIGHT: f32 = 48.0;
/// Between two controls of a group, and what a separator takes between two groups.
pub const FORMAT_GAP: f32 = 2.0;
pub const FORMAT_SEPARATOR: f32 = 17.0;

/// Owner, 2026-12-29: the fixed-height, two-row, mode-aware formatting toolbar is exactly 25 %
/// shorter than the previous two-row bar (0.5.4 / D366). Every vertical measure is scaled by this
/// ratio.
pub const FORMAT_BAR_SCALE: f32 = 0.75;
/// The formatting-bar button height on both wrapped rows (24.375 px at 100 %).
pub const FORMAT_BAR_BUTTON_SIZE: f32 = FORMAT_BUTTON_SIZE * FORMAT_BAR_SCALE;
/// The vector icon inside a shared formatting-bar button (15 px at 100 %).
pub const FORMAT_BAR_ICON_SIZE: f32 = FORMAT_ICON_SIZE * FORMAT_BAR_SCALE;
/// The pre-reduction group-label line baseline: type_scale[0] (12.1) × the D366 ratio
/// 1.25 / 1.1 = 13.75 px at 100 % and text scale 1. The current two-row bar uses
/// [`FORMAT_BAR_LABEL_LINE`], scaled down by [`FORMAT_BAR_SCALE`].
pub const FORMAT_LABEL_LINE: f32 = 13.75;
/// The gap between a group's label line and its buttons before the 25 % reduction.
pub const FORMAT_GROUP_GAP: f32 = 2.0;
/// The vertical gap between the two rows, and the bar's top/bottom padding, before the reduction
/// (the baseline `metrics.space(1)` and 4 px padding at scale 1). The current bar uses
/// [`FORMAT_BAR_GAP`] and [`FORMAT_BAR_PADDING_Y`].
pub const FORMAT_BAR_GAP_BEFORE: f32 = 4.0;
pub const FORMAT_BAR_PADDING_BEFORE: f32 = 4.0;
/// The pre-reduction row height baseline: label line + group gap + button (48.25 px at scale 1).
pub const FORMAT_BAR_BEFORE_ROW_HEIGHT: f32 =
    FORMAT_LABEL_LINE + FORMAT_GROUP_GAP + FORMAT_BUTTON_SIZE;
/// The pre-reduction two-row bar height baseline: 48.25 × 2 + 4 gap + 4 + 4 padding = 108.5 px at
/// scale 1. The current bar height is [`FORMAT_BAR_HEIGHT`].
pub const FORMAT_BAR_BEFORE_HEIGHT: f32 =
    2.0 * FORMAT_BAR_BEFORE_ROW_HEIGHT + FORMAT_BAR_GAP_BEFORE + 2.0 * FORMAT_BAR_PADDING_BEFORE;
/// The reduced group-label line (10.3125 px at 100 %).
pub const FORMAT_BAR_LABEL_LINE: f32 = FORMAT_LABEL_LINE * FORMAT_BAR_SCALE;
/// The reduced gap between label and buttons (1.5 px at 100 %).
pub const FORMAT_BAR_GROUP_GAP: f32 = FORMAT_GROUP_GAP * FORMAT_BAR_SCALE;
/// The reduced gap between the two rows (3 px at 100 %).
pub const FORMAT_BAR_GAP: f32 = FORMAT_BAR_GAP_BEFORE * FORMAT_BAR_SCALE;
/// The reduced top/bottom bar padding (3 px at 100 %).
pub const FORMAT_BAR_PADDING_Y: f32 = FORMAT_BAR_PADDING_BEFORE * FORMAT_BAR_SCALE;
/// One row's reduced height: 10.3125 + 1.5 + 24.375 = 36.1875 px at 100 %.
pub const FORMAT_BAR_ROW_HEIGHT: f32 =
    FORMAT_BAR_LABEL_LINE + FORMAT_BAR_GROUP_GAP + FORMAT_BAR_BUTTON_SIZE;
/// The fixed-height, two-row, mode-aware bar height: 36.1875 × 2 + 3 + 3 + 3 = 81.375 px at
/// 100 %, exactly 25 % below the 108.5 px pre-reduction two-row bar.
pub const FORMAT_BAR_HEIGHT: f32 =
    2.0 * FORMAT_BAR_ROW_HEIGHT + FORMAT_BAR_GAP + 2.0 * FORMAT_BAR_PADDING_Y;

/// Which toolbar groups move into the overflow menu on the canvas card editor's single compact row
/// (D256, TB-4), whose panel is only 400 px wide. `widths` are the groups in drawing order with
/// their drawn width (separators included); `bar` is the room for them. Whole groups move in the
/// order blocks, lists, text, until the rest fits. History, headings and an active table group never
/// move. The result is in the order moved. The main formatting bar wraps its ordered flow across two
/// rows and scales its controls instead; it never collapses to one row.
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

/// Which part of the ordered toolbar flow a group belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarSection {
    /// Shared controls shown in every mode (`history`, `text`), always first in the flow.
    Universal,
    /// Controls of the active tab's mode, after the strong universal/mode divider.
    Mode,
}

/// One group in the single ordered formatting-bar flow before it is wrapped across the two rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ToolbarFlowGroup<'a> {
    /// Stable group id (the [`FormatGroup::id`], a mode group's catalog label key for dynamic
    /// groups, or the pane builder's id).
    pub id: &'a str,
    /// Number of direct controls in the group.
    pub controls: usize,
    /// Universal section or per-mode section.
    pub section: ToolbarSection,
}

/// One contiguous slice of a [`ToolbarFlowGroup`] on one row. A group split at the row break appears
/// once on each row with the same group id and label shown on both parts; `start`/`end` select the
/// group's controls in order without reordering or dropping any control.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolbarSegment<'a> {
    /// Index into the flow-groups slice passed to [`toolbar_lines`].
    pub group: usize,
    /// The group's stable id.
    pub id: &'a str,
    /// Universal section or per-mode section.
    pub section: ToolbarSection,
    /// First control of the group in this segment (inclusive, relative to the group).
    pub start: usize,
    /// One past the last control of the group in this segment (relative to the group).
    pub end: usize,
    /// Draw the strong universal/mode divider before this segment. It is true only on the first
    /// segment of the first active mode group, and only when universal groups precede it.
    pub divider_before: bool,
    /// This segment continues a group whose earlier controls are on the previous row, so its label
    /// is repeated on the continuation.
    pub continuation: bool,
}

/// One row of the wrapped two-row formatting bar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolbarRowLayout<'a> {
    /// Group slices on the row, in drawing order.
    pub segments: Vec<ToolbarSegment<'a>>,
    /// Total controls on the row.
    pub controls: usize,
    /// The width every control on the row receives, in physical pixels. It is the row's available
    /// width after fixed gaps/separators divided by `controls`, rounded down to whole pixels (the
    /// row spreads the remainder between groups); every control on the row uses the same slot.
    pub button: f32,
}

/// How the single ordered formatting-bar flow is wrapped across the two toolbar rows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolbarLines<'a> {
    /// The two wrapped rows. Both are present for any non-empty flow and fill the bar width;
    /// neither row has a fixed membership independent of the other.
    pub lines: Vec<ToolbarRowLayout<'a>>,
    /// Whole per-mode groups moved to the overflow menu, in the order moved (`blocks`, `insert`,
    /// `lists`, `table`). Universal groups never move.
    pub moved: Vec<&'a str>,
}

/// Turns `(group id, control count)` pairs into the ordered flow: groups listed in
/// [`FORMAT_UNIVERSAL_GROUPS`] are [`ToolbarSection::Universal`]; all other groups are
/// [`ToolbarSection::Mode`]. Order is preserved.
pub fn format_flow<'a>(groups: &[(&'a str, usize)]) -> Vec<ToolbarFlowGroup<'a>> {
    groups
        .iter()
        .map(|&(id, controls)| ToolbarFlowGroup {
            id,
            controls,
            section: if FORMAT_UNIVERSAL_GROUPS.contains(&id) {
                ToolbarSection::Universal
            } else {
                ToolbarSection::Mode
            },
        })
        .collect()
}

/// Builds one row from the controls in `from..to` of `active`. `overflow` reserves the `»` button
/// and its separator on the last row when any group has moved to overflow.
fn toolbar_row_layout<'a>(
    groups: &[ToolbarFlowGroup<'a>],
    active: &[usize],
    from: usize,
    to: usize,
    overflow: bool,
    bar: f32,
    unit: f32,
) -> ToolbarRowLayout<'a> {
    let first_mode = active
        .iter()
        .copied()
        .find(|&i| groups[i].section == ToolbarSection::Mode && groups[i].controls > 0);
    let has_universal = active
        .iter()
        .any(|&i| groups[i].section == ToolbarSection::Universal && groups[i].controls > 0);
    let mut segments = Vec::new();
    let mut cursor = 0usize;
    for &index in active {
        let group = &groups[index];
        let start_global = cursor;
        cursor += group.controls;
        if group.controls == 0 {
            continue;
        }
        let lo = from.max(start_global);
        let hi = to.min(cursor);
        if lo >= hi {
            continue;
        }
        let start = lo - start_global;
        let end = hi - start_global;
        segments.push(ToolbarSegment {
            group: index,
            id: group.id,
            section: group.section,
            start,
            end,
            divider_before: group.section == ToolbarSection::Mode
                && Some(index) == first_mode
                && has_universal
                && start == 0,
            continuation: start > 0,
        });
    }
    let controls: usize = segments.iter().map(|s| s.end - s.start).sum();
    let gaps: usize = segments
        .iter()
        .map(|s| (s.end - s.start).saturating_sub(1))
        .sum();
    let separators: usize = segments.len().saturating_sub(1)
        + usize::from(segments.first().is_some_and(|s| s.divider_before));
    let extra = if overflow {
        (FORMAT_BAR_BUTTON_SIZE + FORMAT_SEPARATOR) * unit
    } else {
        0.0
    };
    let fixed = (gaps as f32 * FORMAT_GAP + separators as f32 * FORMAT_SEPARATOR) * unit + extra;
    let button = if controls == 0 {
        0.0
    } else {
        // Whole pixels: rounding every control up would run the row past the window.
        ((bar - fixed) / controls as f32).floor().max(1.0)
    };
    ToolbarRowLayout {
        segments,
        controls,
        button,
    }
}

/// Lays one active flow out across two rows. Candidate cuts are the two balanced control counts
/// (`total / 2` and `total.div_ceil(2)`, which differ by at most one and may split a group at a
/// control boundary); the candidate whose smaller-row slot is widest wins, with the lower cut on a
/// tie. This keeps control counts near-equal while avoiding a fixed-cost imbalance between rows.
fn wrapped_toolbar_layout<'a>(
    groups: &[ToolbarFlowGroup<'a>],
    active: &[usize],
    total: usize,
    overflow: bool,
    bar: f32,
    unit: f32,
) -> Vec<ToolbarRowLayout<'a>> {
    let mut cuts = Vec::new();
    for cut in [total / 2, total.div_ceil(2)] {
        if cut >= 1 && cut < total && !cuts.contains(&cut) {
            cuts.push(cut);
        }
    }
    if cuts.is_empty() {
        cuts.push(total.max(1));
    }
    let mut best: Option<(f32, Vec<ToolbarRowLayout<'a>>)> = None;
    for cut in cuts {
        let first = toolbar_row_layout(groups, active, 0, cut.min(total), false, bar, unit);
        let second = toolbar_row_layout(groups, active, cut.min(total), total, overflow, bar, unit);
        let worst = match (first.controls > 0, second.controls > 0) {
            (true, true) => first.button.min(second.button),
            (true, false) => first.button,
            (false, true) => second.button,
            (false, false) => 0.0,
        };
        if best
            .as_ref()
            .is_none_or(|(best_worst, _)| worst > *best_worst)
        {
            best = Some((worst, vec![first, second]));
        }
    }
    best.map_or_else(Vec::new, |(_, rows)| rows)
}

/// Wraps the single ordered formatting-bar flow across the two rows so both fill `bar`. Universal
/// groups come first, then the per-mode groups; the divider is marked on the first mode segment.
/// Controls are split in flow order at the balanced control boundary, splitting a group across the
/// row break when needed (both segments repeat the label). Each row divides its available width
/// after fixed gaps and separators among its controls, so universal and mode controls on a row get
/// one equal slot and the two balanced rows have near-equal control density. When a row's slot
/// would fall below [`FORMAT_BUTTON_MIN`] (scaled by `unit`), whole groups leave in the order
/// `blocks`, `insert`, `lists`, `table` to the overflow menu and the remaining flow is rebalanced
/// until both rows fit; `history`/`text` never leave. Two rows always remain; there is no
/// one-line collapse.
pub fn toolbar_lines<'a>(groups: &[ToolbarFlowGroup<'a>], bar: f32, unit: f32) -> ToolbarLines<'a> {
    let mut active: Vec<usize> = groups
        .iter()
        .enumerate()
        .filter(|(_, group)| group.controls > 0)
        .map(|(index, _)| index)
        .collect();
    if active.is_empty() {
        return ToolbarLines::default();
    }
    let mut moved = Vec::new();
    let minimum = (FORMAT_BUTTON_MIN * unit).floor();
    loop {
        let total: usize = active.iter().map(|&i| groups[i].controls).sum();
        let lines = wrapped_toolbar_layout(groups, &active, total, !moved.is_empty(), bar, unit);
        let fits = lines
            .iter()
            .filter(|row| row.controls > 0)
            .all(|row| row.button >= minimum);
        if fits {
            return ToolbarLines { lines, moved };
        }
        let next = ["blocks", "insert", "lists", "table"]
            .into_iter()
            .find_map(|candidate| {
                active
                    .iter()
                    .copied()
                    .find(|&i| groups[i].id == candidate)
                    .map(|i| (i, groups[i].id))
            });
        let Some((index, id)) = next else {
            return ToolbarLines { lines, moved };
        };
        active.retain(|&i| i != index);
        moved.push(id);
    }
}

/// The compact label-button width of one draw.io toolbar control at UI scale 1. It grows with the
/// label text (CommitMono is monospaced, so the character count is the measure) instead of being
/// stretched to fill the bar: "Save" and "Fit" stay small while "Bring to front" and "Duplicate
/// page" still fit their text. The draw.io builder sets each button to this width and
/// [`drawio_toolbar_lines`] balances the two rows with the same values.
pub fn drawio_button_width(label: &str) -> f32 {
    let text = label.chars().count() as f32 * 8.6 + 20.0;
    text.max(44.0)
}

/// The horizontal room of one compact draw.io row: its control widths plus the inner gaps and the
/// group dividers the renderer draws between its segments.
fn drawio_row_width(
    layout: &ToolbarRowLayout<'_>,
    widths: &[f32],
    from: usize,
    to: usize,
    unit: f32,
) -> f32 {
    let end = to.min(widths.len());
    let start = from.min(end);
    let controls: f32 = widths[start..end].iter().sum();
    let gaps: usize = layout
        .segments
        .iter()
        .map(|segment| (segment.end - segment.start).saturating_sub(1))
        .sum();
    let separators = layout.segments.len().saturating_sub(1)
        + usize::from(
            layout
                .segments
                .first()
                .is_some_and(|segment| segment.divider_before),
        );
    controls + (gaps as f32 * FORMAT_GAP + separators as f32 * FORMAT_SEPARATOR) * unit
}

/// Wraps the draw.io toolbar flow across the same two rows at the same universal/mode divider as
/// [`toolbar_lines`], but chooses the control boundary that balances the rows' compact control
/// widths instead of the controls' count. Each control keeps its own width from the builder
/// ([`drawio_button_width`] for label buttons, [`FORMAT_BAR_BUTTON_SIZE`] for the universal icon
/// buttons), so the row does not stretch a handful of controls across the whole window. `widths`
/// holds one width (physical pixels) per active control in flow order. The function is opt-in:
/// Markdown, PDF, Mermaid, Excalidraw and Base keep the equal-slot `toolbar_lines` layout.
pub fn drawio_toolbar_lines<'a>(
    groups: &[ToolbarFlowGroup<'a>],
    widths: &[f32],
    bar: f32,
    unit: f32,
) -> ToolbarLines<'a> {
    let active: Vec<usize> = groups
        .iter()
        .enumerate()
        .filter(|(_, group)| group.controls > 0)
        .map(|(index, _)| index)
        .collect();
    let total: usize = active.iter().map(|&index| groups[index].controls).sum();
    if total == 0 {
        return ToolbarLines::default();
    }
    if total == 1 {
        let first = toolbar_row_layout(groups, &active, 0, total, false, bar, unit);
        return ToolbarLines {
            lines: vec![first],
            moved: Vec::new(),
        };
    }
    let mut best: Option<((u8, f32, f32), ToolbarLines<'a>)> = None;
    for cut in 1..total {
        let first = toolbar_row_layout(groups, &active, 0, cut, false, bar, unit);
        let second = toolbar_row_layout(groups, &active, cut, total, false, bar, unit);
        if first.controls == 0 || second.controls == 0 {
            continue;
        }
        let first_width = drawio_row_width(&first, widths, 0, cut, unit);
        let second_width = drawio_row_width(&second, widths, cut, total, unit);
        let fits = u8::from(first_width > bar || second_width > bar);
        let key = (
            fits,
            first_width.max(second_width),
            (first_width - second_width).abs(),
        );
        if best.as_ref().is_none_or(|(best_key, _)| key < *best_key) {
            best = Some((
                key,
                ToolbarLines {
                    lines: vec![first, second],
                    moved: Vec::new(),
                },
            ));
        }
    }
    best.map_or_else(ToolbarLines::default, |(_, lines)| lines)
}

/// The groups in the order they are drawn.
pub fn format_groups() -> &'static [FormatGroup] {
    FORMAT_GROUPS
}

/// The Markdown formatting buttons in a fixed order: the universal section uses history/text in
/// every mode, Markdown's per-mode section uses the remaining [`FORMAT_GROUPS`], and a non-Markdown
/// mode uses its own controls from [`mode_toolbar_groups`] after the divider; every button is one
/// click away, never in a nested menu.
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
        id: "insert.pdf",
        icon: "pdf",
        label_key: "insert.pdf",
        group: "insert",
    },
    FormatButton {
        id: "insert.mermaid",
        icon: "flow",
        label_key: "insert.mermaid",
        group: "insert",
    },
    FormatButton {
        id: "insert.excalidraw",
        icon: "pen",
        label_key: "insert.excalidraw",
        group: "insert",
    },
    FormatButton {
        id: "insert.drawio",
        icon: "boxes",
        label_key: "insert.drawio",
        group: "insert",
    },
    FormatButton {
        id: "insert.canvas",
        icon: "board",
        label_key: "insert.canvas",
        group: "insert",
    },
    FormatButton {
        id: "insert.file",
        icon: "attach",
        label_key: "insert.file",
        group: "insert",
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

/// The small diagrams the Insert buttons start with. Each draws at once, so what is inserted is seen.
pub const MERMAID_STARTER: &str = "flowchart LR\n    A[Start] --> B[Finish]\n";
pub const EXCALIDRAW_STARTER: &str = r##"{"type":"excalidraw","version":2,"source":"regolith","elements":[
{"id":"box","type":"rectangle","x":0,"y":0,"width":240,"height":100,"angle":0,"strokeColor":"#1e1e1e","backgroundColor":"transparent","fillStyle":"solid","strokeWidth":2,"strokeStyle":"solid","roughness":1,"opacity":100,"seed":1,"version":1,"versionNonce":1,"isDeleted":false,"groupIds":[],"boundElements":[],"link":null,"locked":false,"updated":0},
{"id":"label","type":"text","x":60,"y":36,"width":120,"height":25,"angle":0,"strokeColor":"#1e1e1e","backgroundColor":"transparent","fillStyle":"solid","strokeWidth":1,"strokeStyle":"solid","roughness":1,"opacity":100,"seed":2,"version":1,"versionNonce":2,"isDeleted":false,"groupIds":[],"boundElements":[],"link":null,"locked":false,"updated":0,"text":"New drawing","originalText":"New drawing","fontSize":20,"fontFamily":1,"textAlign":"left","verticalAlign":"top","baseline":18,"containerId":null,"lineHeight":1.25,"autoResize":false}
],"appState":{},"files":{}}
"##;
pub const DRAWIO_STARTER: &str = r#"<mxfile host="app.diagrams.net"><diagram name="Page-1"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="2" value="Start" vertex="1" parent="1"><mxGeometry x="60" y="60" width="120" height="60" as="geometry"/></mxCell>
<mxCell id="3" value="Finish" vertex="1" parent="1"><mxGeometry x="280" y="60" width="120" height="60" as="geometry"/></mxCell>
<mxCell id="4" edge="1" source="2" target="3" parent="1"><mxGeometry relative="1" as="geometry"/></mxCell>
</root></mxGraphModel></diagram></mxfile>
"#;

fn fence(kind: &str, body: &str) -> String {
    format!("```{kind}\n{body}```\n")
}

/// The files an existing-file Insert command lists: an extension without its dot, `""` for every
/// file. `None` for a command that does not pick a file. The old `insert.pdf` and `insert.canvas`
/// toolbar ids stay the existing-file leaves, so their buttons keep opening the filtered picker.
pub fn insert_picker(command_id: &str) -> Option<&'static str> {
    match command_id {
        "insert.pdf" => Some("pdf"),
        "insert.canvas" => Some("canvas"),
        "insert.file" => Some(""),
        "insert.existing_mermaid" => Some("mermaid,mmd"),
        "insert.existing_drawio" => Some("drawio"),
        "insert.existing_excalidraw" => Some("excalidraw"),
        _ => None,
    }
}

/// The text an insert command puts at the caret: a fenced block holding a small valid starter, or
/// `None` for a command that is not a block insert. The text is the same as the starters of the
/// `blocks` crate, so what the menu inserts always renders. The Mermaid, Excalidraw and draw.io
/// ids are the Insert → <kind> → Insert new leaves and stay the toolbar buttons' own ids too.
pub fn block_insert_text(command_id: &str) -> Option<String> {
    let kind = match command_id {
        "block.chart" => "rg-chart",
        "block.query" => "rg-query",
        "block.svg" => "rg-svg",
        "block.html" => "rg-html",
        "insert.mermaid" => return Some(fence("mermaid", MERMAID_STARTER)),
        "insert.excalidraw" => return Some(fence("excalidraw", EXCALIDRAW_STARTER)),
        "insert.drawio" => return Some(fence("drawio", DRAWIO_STARTER)),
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

    fn toolbar() -> Vec<(&'static str, usize)> {
        format_groups()
            .iter()
            .map(|g| {
                let count = format_buttons().iter().filter(|b| b.group == g.id).count();
                (g.id, count)
            })
            .collect()
    }

    /// Owner, 2026-12-29: a fixed two-row bar whose rows scale horizontally with the window;
    /// owner, 2026-12-30: one ordered flow wrapped at a balanced control count across the rows.
    #[test]
    fn the_toolbar_fills_the_window_at_every_width() {
        let groups = toolbar();
        let flow = format_flow(&groups);
        assert_eq!(format_universal_groups(), &["history", "text"][..]);
        assert_eq!(
            FORMAT_MARKDOWN_GROUPS,
            &["headings", "lists", "blocks", "insert", "table"][..]
        );
        for (index, group) in flow.iter().enumerate() {
            assert_eq!(group.id, groups[index].0);
            assert_eq!(group.controls, groups[index].1);
            assert_eq!(
                group.section,
                if FORMAT_UNIVERSAL_GROUPS.contains(&group.id) {
                    ToolbarSection::Universal
                } else {
                    ToolbarSection::Mode
                }
            );
        }
        let overflow_order = ["blocks", "insert", "lists", "table"];
        let position = |id: &str| overflow_order.iter().position(|candidate| *candidate == id);
        for unit in [0.9f32, 1.0, 1.1, 1.25] {
            for width in (700..=5120).step_by(37) {
                let bar = width as f32;
                let layout = toolbar_lines(&flow, bar, unit);
                assert_eq!(layout.lines.len(), 2, "{width}: always two rows");
                assert!(
                    layout.moved.iter().all(|id| position(id).is_some()),
                    "{width}: only whole per-mode groups move to overflow"
                );
                assert!(
                    layout
                        .moved
                        .windows(2)
                        .all(|pair| position(pair[0]) < position(pair[1])),
                    "{width}: overflow keeps the documented order"
                );
                let active: Vec<(usize, usize)> = flow
                    .iter()
                    .enumerate()
                    .filter(|(_, group)| !layout.moved.contains(&group.id))
                    .flat_map(|(index, group)| {
                        (0..group.controls).map(move |control| (index, control))
                    })
                    .collect();
                let mut shown = Vec::new();
                let mut dividers = 0usize;
                let first_mode = flow
                    .iter()
                    .enumerate()
                    .find(|(_, group)| {
                        group.section == ToolbarSection::Mode
                            && group.controls > 0
                            && !layout.moved.contains(&group.id)
                    })
                    .map(|(index, _)| index);
                let has_universal = flow.iter().any(|group| {
                    group.section == ToolbarSection::Universal
                        && group.controls > 0
                        && !layout.moved.contains(&group.id)
                });
                for (k, line) in layout.lines.iter().enumerate() {
                    let mut controls = 0usize;
                    for segment in &line.segments {
                        let group = &flow[segment.group];
                        assert_eq!(segment.id, group.id);
                        assert_eq!(segment.section, group.section);
                        assert!(segment.start < segment.end && segment.end <= group.controls);
                        assert_eq!(segment.continuation, segment.start > 0);
                        let expected_divider = group.section == ToolbarSection::Mode
                            && Some(segment.group) == first_mode
                            && has_universal
                            && segment.start == 0;
                        assert_eq!(segment.divider_before, expected_divider);
                        if expected_divider {
                            dividers += 1;
                        }
                        for control in segment.start..segment.end {
                            shown.push((segment.group, control));
                            controls += 1;
                        }
                    }
                    assert_eq!(line.controls, controls, "{width} at {unit}: row {k} count");
                    let gaps: usize = line
                        .segments
                        .iter()
                        .map(|segment| (segment.end - segment.start).saturating_sub(1))
                        .sum();
                    let separators = line.segments.len().saturating_sub(1)
                        + usize::from(
                            line.segments
                                .first()
                                .is_some_and(|segment| segment.divider_before),
                        );
                    let extra = if k + 1 == layout.lines.len() && !layout.moved.is_empty() {
                        (FORMAT_BAR_BUTTON_SIZE + FORMAT_SEPARATOR) * unit
                    } else {
                        0.0
                    };
                    let fixed = (gaps as f32 * FORMAT_GAP + separators as f32 * FORMAT_SEPARATOR)
                        * unit
                        + extra;
                    let expected = if controls == 0 {
                        0.0
                    } else {
                        ((bar - fixed) / controls as f32).floor().max(1.0)
                    };
                    assert!(
                        (line.button - expected).abs() < 0.001,
                        "{width} at {unit}: row {k} slot {} != {expected}",
                        line.button
                    );
                    let used = controls as f32 * line.button + fixed;
                    assert!(
                        used <= bar + 0.01,
                        "{width} at {unit}: line {k} is {used} wide"
                    );
                    if line.button > 1.0 {
                        assert!(
                            used > bar - controls as f32 - 0.01,
                            "{width} at {unit}: line {k} leaves {} px empty",
                            bar - used
                        );
                    }
                    if controls > 0 {
                        assert!(
                            line.button >= (FORMAT_BUTTON_MIN * unit).floor(),
                            "{width} at {unit}: line {k} slot {} is below the clickable minimum",
                            line.button
                        );
                    }
                }
                assert_eq!(
                    shown, active,
                    "{width}: every active control, in flow order"
                );
                assert_eq!(
                    dividers,
                    usize::from(first_mode.is_some() && has_universal),
                    "{width}: one universal/mode divider, on the first mode segment"
                );
                assert!(
                    layout.lines[0].controls.abs_diff(layout.lines[1].controls) <= 1,
                    "{width}: rows are balanced ({} vs {})",
                    layout.lines[0].controls,
                    layout.lines[1].controls
                );
            }
        }
        // Pinned Markdown wrap at 1920x1080: universal history/text first, then balanced rows
        // that split the blocks group and repeat its label as a continuation on the second row.
        let markdown = toolbar_lines(&flow, 1920.0, 1.0);
        assert!(markdown.moved.is_empty());
        assert_eq!(markdown.lines.len(), 2);
        assert_eq!(markdown.lines[0].controls, 31);
        assert_eq!(markdown.lines[1].controls, 31);
        let row_ids = |line: &ToolbarRowLayout<'_>| -> Vec<String> {
            line.segments
                .iter()
                .map(|segment| segment.id.to_string())
                .collect()
        };
        assert_eq!(
            row_ids(&markdown.lines[0]),
            ["history", "text", "headings", "lists", "blocks"]
        );
        assert!(markdown.lines[0].segments[2].divider_before);
        let split = markdown.lines[0].segments.last().expect("blocks segment");
        assert_eq!((split.id, split.start, split.end), ("blocks", 0, 3));
        assert_eq!(row_ids(&markdown.lines[1]), ["blocks", "insert", "table"]);
        let continuation = &markdown.lines[1].segments[0];
        assert!(continuation.continuation);
        assert_eq!((continuation.id, continuation.start), ("blocks", 3));
        assert!(!continuation.divider_before);
        // The bar stays two rows at every width: there is no one-line collapse.
        assert_eq!(toolbar_lines(&flow, 1263.0, 1.0).lines.len(), 2);
        assert_eq!(toolbar_lines(&flow, 2543.0, 1.0).lines.len(), 2);
        // Narrow enough and every whole movable per-mode group leaves in order; universal stays,
        // as does the Headings group, which is not in the documented overflow candidates.
        let narrow = toolbar_lines(&flow, 300.0, 1.0);
        assert_eq!(narrow.moved, ["blocks", "insert", "lists", "table"]);
        assert_eq!(narrow.lines.len(), 2);
        let mut kept: Vec<&str> = narrow
            .lines
            .iter()
            .flat_map(|line| line.segments.iter().map(|segment| segment.id))
            .collect();
        kept.dedup();
        assert_eq!(kept, ["history", "text", "headings"]);
        assert!(
            kept.iter()
                .all(|id| matches!(*id, "history" | "text" | "headings"))
        );
    }

    #[test]
    fn horizontal_scaling_grows_every_row_with_the_window() {
        let groups = toolbar();
        let flow = format_flow(&groups);
        let narrow = toolbar_lines(&flow, 1600.0, 1.0);
        let wide = toolbar_lines(&flow, 2400.0, 1.0);
        assert!(narrow.moved.is_empty() && wide.moved.is_empty());
        assert_eq!(narrow.lines.len(), 2);
        assert_eq!(wide.lines.len(), 2);
        assert_eq!(narrow.lines[0].controls, 31);
        assert_eq!(narrow.lines[1].controls, 31);
        assert!(wide.lines[0].button > narrow.lines[0].button);
        assert!(wide.lines[1].button > narrow.lines[1].button);
        assert!(wide.lines[0].button >= FORMAT_BAR_BUTTON_SIZE);
        assert!(wide.lines[1].button >= FORMAT_BAR_BUTTON_SIZE);
        // Both rows share the same width formula: all controls on a row get one width.
        for row in [&narrow, &wide] {
            assert_eq!(row.lines.len(), 2);
            for line in &row.lines {
                assert!(line.button > 0.0);
                assert!(
                    line.segments
                        .iter()
                        .all(|segment| segment.start < segment.end)
                );
            }
        }
    }

    #[test]
    fn row_membership_is_fixed_and_changes_with_the_mode() {
        assert_eq!(format_universal_groups(), &["history", "text"][..]);
        assert_eq!(
            format_mode_groups(ToolbarMode::Markdown),
            FORMAT_MARKDOWN_GROUPS.to_vec()
        );
        let flow = format_flow(&toolbar());
        assert_eq!(
            flow.iter()
                .filter(|group| group.section == ToolbarSection::Universal)
                .map(|group| group.id)
                .collect::<Vec<_>>(),
            format_universal_groups()
        );
        for mode in ToolbarMode::ALL {
            let universal = format_universal_groups();
            assert!(universal.contains(&"history") && universal.contains(&"text"));
            let mode_groups = format_mode_groups(mode);
            assert!(!mode_groups.is_empty(), "{mode:?} has its own groups");
            if mode != ToolbarMode::Markdown {
                assert!(
                    mode_groups.iter().all(|id| !universal.contains(id)),
                    "{mode:?} mode groups are separate from the universal groups"
                );
                assert_ne!(mode_groups, FORMAT_MARKDOWN_GROUPS.to_vec());
                assert!(!mode_toolbar_groups(mode).is_empty());
                let mode_flow = format_flow(
                    &format_groups()
                        .iter()
                        .map(|group| (group.id, 1))
                        .chain(mode_toolbar_groups(mode).iter().map(|group| (group.id, 1)))
                        .collect::<Vec<_>>(),
                );
                assert!(
                    mode_flow
                        .iter()
                        .take(universal.len())
                        .all(|group| group.section == ToolbarSection::Universal)
                );
                assert!(
                    mode_flow
                        .iter()
                        .skip(universal.len())
                        .all(|group| group.section == ToolbarSection::Mode)
                );
            }
        }
        let markdown = FORMAT_MARKDOWN_GROUPS;
        for mode in [
            ToolbarMode::Pdf,
            ToolbarMode::Mermaid,
            ToolbarMode::Excalidraw,
            ToolbarMode::Base,
            ToolbarMode::Drawio,
            ToolbarMode::Canvas,
        ] {
            let ids = format_mode_groups(mode);
            assert!(ids.iter().all(|id| !markdown.contains(id)), "{mode:?}");
        }
        // The universal controls are the same fixed set in every mode.
        let universal_controls: Vec<&str> = format_buttons()
            .iter()
            .filter(|b| FORMAT_UNIVERSAL_GROUPS.contains(&b.group))
            .map(|b| b.id)
            .collect();
        assert_eq!(universal_controls.len(), 14);
        for id in [
            "format.undo",
            "format.redo",
            "format.bold",
            "format.underline",
        ] {
            assert!(
                universal_controls.contains(&id),
                "missing fixed universal control {id}"
            );
        }
    }

    #[test]
    fn basic_commands_route_or_disable_with_a_reason_per_mode() {
        assert!(
            ToolbarMode::Markdown
                .universal_unavailable_reason("format.bold")
                .is_none()
        );
        for mode in [
            ToolbarMode::Mermaid,
            ToolbarMode::Excalidraw,
            ToolbarMode::Base,
            ToolbarMode::Drawio,
            ToolbarMode::Canvas,
        ] {
            assert!(mode.routes_undo_redo());
            assert!(mode.universal_unavailable_reason("format.undo").is_none());
            assert!(mode.universal_unavailable_reason("format.redo").is_none());
            assert_eq!(
                mode.universal_unavailable_reason("format.bold"),
                Some("format.unavailable.mode")
            );
        }
        assert!(!ToolbarMode::Pdf.routes_undo_redo());
        assert_eq!(
            ToolbarMode::Pdf.universal_unavailable_reason("format.undo"),
            Some("format.unavailable.no_history")
        );
        assert_eq!(
            ToolbarMode::Pdf.universal_unavailable_reason("format.redo"),
            Some("format.unavailable.no_history")
        );
        assert_eq!(
            ToolbarMode::Pdf.universal_unavailable_reason("format.italic"),
            Some("format.unavailable.mode")
        );
        // No duplicate undo/redo controls remain in Base or draw.io row 2.
        for mode in [ToolbarMode::Base, ToolbarMode::Drawio] {
            assert!(mode_toolbar_groups(mode).iter().all(|group| {
                group.controls.iter().all(|&(id, _)| {
                    id != "base-undo"
                        && id != "base-redo"
                        && id != "drawio-undo"
                        && id != "drawio-redo"
                })
            }));
        }
    }

    #[test]
    fn the_toolbar_height_is_exactly_a_quarter_shorter() {
        assert!((FORMAT_BAR_BEFORE_ROW_HEIGHT - 48.25).abs() < 0.001);
        assert!((FORMAT_BAR_BEFORE_HEIGHT - 108.5).abs() < 0.001);
        assert!((FORMAT_BAR_ROW_HEIGHT - 36.1875).abs() < 0.001);
        assert!((FORMAT_BAR_HEIGHT - 81.375).abs() < 0.001);
        assert!((FORMAT_BAR_HEIGHT - FORMAT_BAR_BEFORE_HEIGHT * 0.75).abs() < 0.001);
        assert!((FORMAT_BAR_ROW_HEIGHT - FORMAT_BAR_BEFORE_ROW_HEIGHT * 0.75).abs() < 0.001);
        assert!((FORMAT_BAR_BUTTON_SIZE - 24.375).abs() < 0.001);
        assert!((FORMAT_BAR_ICON_SIZE - 15.0).abs() < 0.001);
        assert!((FORMAT_BAR_LABEL_LINE - 10.3125).abs() < 0.001);
        assert!((FORMAT_BAR_GROUP_GAP - 1.5).abs() < 0.001);
        assert!((FORMAT_BAR_GAP - 3.0).abs() < 0.001);
        assert!((FORMAT_BAR_PADDING_Y - 3.0).abs() < 0.001);
        for unit in [0.9f32, 1.0, 1.25, 1.5, 2.0] {
            let before = FORMAT_BAR_BEFORE_HEIGHT * unit;
            let after = FORMAT_BAR_HEIGHT * unit;
            assert!((after - before * 0.75).abs() < 0.001, "unit {unit}");
        }
        const { assert!(FORMAT_BAR_BUTTON_SIZE >= 24.0, "still a clickable height") };
        const { assert!(FORMAT_BAR_ICON_SIZE >= 15.0, "still a readable icon") };
    }

    /// Every Insert button either lists files or puts in a diagram that draws.
    #[test]
    fn every_insert_button_has_something_to_insert() {
        let ids: Vec<&str> = format_buttons()
            .iter()
            .filter(|b| b.group == "insert")
            .map(|b| b.id)
            .collect();
        assert_eq!(ids.len(), 6);
        for id in ids {
            assert_ne!(
                insert_picker(id).is_some(),
                block_insert_text(id).is_some(),
                "{id} does one of the two"
            );
        }
        for (name, scene) in [
            ("a.excalidraw", EXCALIDRAW_STARTER),
            ("a.drawio", DRAWIO_STARTER),
        ] {
            let diagram = regolith_markdown_diagram_view::detect(name, scene.as_bytes())
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            let svg = regolith_markdown_diagram_view::to_svg(&diagram)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(
                svg.contains("New drawing") || svg.contains("Finish"),
                "{svg}"
            );
        }
        assert_eq!(
            block_insert_text("insert.mermaid").as_deref(),
            Some("```mermaid\nflowchart LR\n    A[Start] --> B[Finish]\n```\n")
        );
    }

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
