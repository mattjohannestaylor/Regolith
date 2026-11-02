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

// ---- toolbar, bubble and slash menu (REQ-CMD-2) ----------------------------------------------------------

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
///
/// Not implemented yet: Gate 1 task B14.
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
///
/// Not implemented yet: Gate 1 task B14.
pub fn bubble_visible(selection_is_empty: bool, mode: EditorMode, pointer_down: bool) -> bool {
    crate::shell::bubble(selection_is_empty, mode, pointer_down)
}

/// The slash menu for what was typed after `/`: enabled block-insertion commands (ids starting with
/// `block.` `[A]`) whose label contains the query, ignoring case, sorted by label, each with its
/// shortcut.
///
/// Not implemented yet: Gate 1 task B14.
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
        enabled_when: regolith_markdown_app_model::EnabledWhen { requires: vec![], excludes: vec![] },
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
///
/// Not implemented yet: Gate 1 task B14.
pub fn node_radius(degree: usize) -> f32 {
    crate::shell::radius(degree)
}

/// Build the scene (REQ-GRPH-5): a circle per node that has a position, a line per edge whose ends
/// both have one, a label per node. Colors come only from `theme`'s tokens: notes `text`,
/// attachments `text-muted`, tags `link`, ghosts `border`, lines `border`; the active note is
/// `accent`. With a hovered node (REQ-GRPH-6) its edges are `accent`, its neighbors keep their
/// color, and every other node and edge is drawn `border` so the neighborhood stands out `[A]`.
///
/// Not implemented yet: Gate 1 task B14.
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
///
/// Not implemented yet: Gate 1 task B14.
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
///
/// Not implemented yet: Gate 1 task B14.
pub fn choose_adapter(adapters: &[AdapterInfo]) -> Option<usize> {
    crate::shell::adapter(adapters)
}

// ---- the terminal-style palette and the visual audit (REQ-VIS-2 to 7) -----------------------------------

/// The color tokens a terminal-style theme adds to the required ones (REQ-VIS-5): `cursor` and
/// `ansi-0` to `ansi-15`. What is missing from `theme`, as token names, in that order. Pure.
///
/// Not implemented yet: Gate 1 task B14.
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
///
/// Not implemented yet: Gate 1 task B14.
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
