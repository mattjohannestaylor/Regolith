//! The pure side of splits and saved layout (REQ-WIN-5, REQ-WIN-6, AC-WIN-5, D99). No gpui: the window keeps up to
//! two panes in its centre column, and this module converts between that and the workspace's `PaneNode` tree, so the
//! conversion is tested without a window.
//!
//! The window never builds more than two panes. A saved tree with more leaves is folded: the first leaf is the first
//! pane, and the tabs of every other leaf follow in the second, in order, so no tab is lost.

use regolith_markdown_workspace::{
    DEFAULT_PANEL_WIDTH, Geometry, PaneLayout, PaneNode, SplitDirection, WindowLayout,
};

/// A pane may take at most this share of the column, and at least `1 - MAX_RATIO`.
pub const MIN_RATIO: f32 = 0.15;
pub const MAX_RATIO: f32 = 0.85;

/// A side pane's width limits and its share of the window (D277). The default is the fixed width D254 gave both
/// panes, so a window that never dragged one opens exactly as before.
pub const MIN_PANEL_PX: f32 = 160.0;
pub const MAX_PANEL_PX: f32 = 480.0;
pub const DEFAULT_PANEL_PX: f32 = DEFAULT_PANEL_WIDTH;
/// No pane takes more than this share of the live viewport, so the centre keeps room on a narrow window.
pub const MAX_PANEL_SHARE: f32 = 0.35;

/// A split ratio kept inside the allowed range; a value that is not a number becomes one half.
pub fn clamp_ratio(ratio: f32) -> f32 {
    if ratio.is_nan() {
        0.5
    } else {
        ratio.clamp(MIN_RATIO, MAX_RATIO)
    }
}

/// The window's panes as the workspace stores them.
#[derive(Clone, Debug, PartialEq)]
pub struct Panes {
    /// The pane at the left (side by side) or the top (one above the other).
    pub first: PaneLayout,
    /// The other pane, with how the column is divided and the first pane's share. `None` when there is no split.
    pub second: Option<(SplitDirection, f32, PaneLayout)>,
}

/// The saved tree of a window's panes.
pub fn to_node(panes: &Panes) -> PaneNode {
    match &panes.second {
        None => PaneNode::Leaf(panes.first.clone()),
        Some((direction, ratio, second)) => PaneNode::Split {
            direction: *direction,
            ratio: clamp_ratio(*ratio),
            first: Box::new(PaneNode::Leaf(panes.first.clone())),
            second: Box::new(PaneNode::Leaf(second.clone())),
        },
    }
}

/// The saved layout of a window.
pub fn to_window_layout(panes: &Panes, geometry: Option<Geometry>) -> WindowLayout {
    WindowLayout {
        geometry,
        root: to_node(panes),
        sidebar: None,
        files_width: DEFAULT_PANEL_PX,
        files_collapsed: false,
        outline_width: DEFAULT_PANEL_PX,
        outline_collapsed: false,
    }
}

fn leaves(
    node: &PaneNode,
    out: &mut Vec<PaneLayout>,
    first_split: &mut Option<(SplitDirection, f32)>,
) {
    match node {
        PaneNode::Leaf(layout) => out.push(layout.clone()),
        PaneNode::Split {
            direction,
            ratio,
            first,
            second,
        } => {
            if first_split.is_none() {
                *first_split = Some((*direction, *ratio));
            }
            leaves(first, out, first_split);
            leaves(second, out, first_split);
        }
    }
}

/// Fold a saved tree into at most two panes. The direction and ratio are those of the outermost split. An empty
/// second pane (a split whose other side has no tabs) is dropped, so there is no split to show.
pub fn from_node(root: &PaneNode) -> Panes {
    let mut all = Vec::new();
    let mut split = None;
    leaves(root, &mut all, &mut split);
    let mut iter = all.into_iter();
    let first = iter.next().unwrap_or(PaneLayout {
        tabs: Vec::new(),
        active: 0,
    });
    let mut second = PaneLayout {
        tabs: Vec::new(),
        active: 0,
    };
    for (i, leaf) in iter.enumerate() {
        if i == 0 {
            second = leaf;
        } else {
            second.tabs.extend(leaf.tabs);
        }
    }
    let second = match (split, second.tabs.is_empty()) {
        (Some((direction, ratio)), false) => {
            let active = second.active.min(second.tabs.len() - 1);
            Some((
                direction,
                clamp_ratio(ratio),
                PaneLayout { active, ..second },
            ))
        }
        _ => None,
    };
    let active = first.active.min(first.tabs.len().saturating_sub(1));
    Panes {
        first: PaneLayout { active, ..first },
        second,
    }
}

/// The first pane's share after the divider was dragged `delta` logical pixels (positive: towards the second pane)
/// from where it started at `start_ratio`, in a column `total` pixels long. Kept inside the allowed range; a column
/// with no length changes nothing.
pub fn ratio_from_drag(start_ratio: f32, delta: f32, total: f32) -> f32 {
    if total.is_nan() || total <= 0.0 || !delta.is_finite() {
        return clamp_ratio(start_ratio);
    }
    clamp_ratio(start_ratio + delta / total)
}

/// A side pane's width kept inside its limits for a window `viewport` pixels wide (D277). The 35 % share caps a
/// wide pane on a narrow window; where the cap falls below the 160 px minimum the cap wins, because a window too
/// narrow for two minimum panes still has to lay them out. A width that is not a finite number becomes the
/// default, so a damaged saved value cannot produce a NaN layout.
pub fn clamp_panel_width(width: f32, viewport: f32) -> f32 {
    if !width.is_finite() {
        return DEFAULT_PANEL_PX;
    }
    let cap = if viewport.is_finite() && viewport > 0.0 {
        (viewport * MAX_PANEL_SHARE).min(MAX_PANEL_PX)
    } else {
        MAX_PANEL_PX
    };
    width.clamp(MIN_PANEL_PX.min(cap), cap)
}

/// A side pane's width after its handle was dragged `delta` logical pixels (positive: towards the centre of the
/// window) from `start_width`, in a window `viewport` pixels wide. A drag that is not a number changes nothing, and
/// the result is clamped like a saved width.
pub fn panel_width_from_drag(start_width: f32, delta: f32, viewport: f32) -> f32 {
    if !delta.is_finite() {
        return clamp_panel_width(start_width, viewport);
    }
    clamp_panel_width(start_width + delta, viewport)
}

/// Where a tab goes when the split is closed: the second pane's tabs follow the first's, and the tab that was active
/// in the pane being closed stays active. Returns the merged tabs' active index.
pub fn merged_active(first_len: usize, second_active: usize) -> usize {
    first_len + second_active
}

#[cfg(test)]
mod tests {
    use super::*;
    use regolith_markdown_editor_core::{EditorMode, Selection};
    use regolith_markdown_vault_core::VaultPath;
    use regolith_markdown_workspace::TabLayout;

    // `folds` is a Vec of ranges; one fold is the case under test.
    #[allow(clippy::single_range_in_vec_init)]
    fn tab(path: &str) -> TabLayout {
        TabLayout {
            path: VaultPath::new(path).expect("a valid path"),
            mode: EditorMode::LivePreview,
            selections: vec![Selection::caret(3)],
            scroll: 12.5,
            folds: vec![1..4],
        }
    }

    fn pane(paths: &[&str], active: usize) -> PaneLayout {
        PaneLayout {
            tabs: paths.iter().map(|p| tab(p)).collect(),
            active,
        }
    }

    #[test]
    fn the_ratio_stays_in_range() {
        assert_eq!(clamp_ratio(0.5), 0.5);
        assert_eq!(clamp_ratio(0.0), MIN_RATIO);
        assert_eq!(clamp_ratio(2.0), MAX_RATIO);
        assert_eq!(clamp_ratio(f32::NAN), 0.5);
    }

    #[test]
    fn a_panel_width_stays_inside_its_limits() {
        // Inside the range, the width is kept.
        assert_eq!(clamp_panel_width(260.0, 1280.0), 260.0);
        // Both bounds, and the default width is inside them.
        assert_eq!(clamp_panel_width(20.0, 1280.0), MIN_PANEL_PX);
        assert_eq!(clamp_panel_width(900.0, 1600.0), MAX_PANEL_PX);
        assert!((MIN_PANEL_PX..=MAX_PANEL_PX).contains(&DEFAULT_PANEL_PX));
        // A narrow window caps the pane at 35 % of it, before the 480 px limit is reached.
        assert_eq!(clamp_panel_width(900.0, 1280.0), 448.0);
        assert_eq!(clamp_panel_width(400.0, 800.0), 280.0);
        // A viewport no wider than the cap falling under the minimum keeps both panes layoutable.
        assert_eq!(clamp_panel_width(400.0, 400.0), 140.0);
        // A width or viewport that is not a number cannot leak into the layout.
        assert_eq!(clamp_panel_width(f32::NAN, 1280.0), DEFAULT_PANEL_PX);
        assert_eq!(clamp_panel_width(260.0, f32::NAN), 260.0);
        assert_eq!(clamp_panel_width(260.0, 0.0), 260.0);
    }

    #[test]
    fn a_panel_drag_moves_the_width_and_clamps_at_the_ends() {
        // Dragging towards the centre widens the pane, away from it narrows it.
        assert_eq!(panel_width_from_drag(260.0, 60.0, 1280.0), 320.0);
        assert_eq!(panel_width_from_drag(260.0, -60.0, 1280.0), 200.0);
        // Both ends stop at the limit rather than running away.
        assert_eq!(
            panel_width_from_drag(MIN_PANEL_PX, -500.0, 1280.0),
            MIN_PANEL_PX
        );
        assert_eq!(
            panel_width_from_drag(MAX_PANEL_PX, 500.0, 1600.0),
            MAX_PANEL_PX
        );
        // A drag that is not a number leaves the width where it was.
        assert_eq!(
            panel_width_from_drag(260.0, f32::NAN, 1280.0),
            clamp_panel_width(260.0, 1280.0)
        );
    }

    #[test]
    fn one_pane_is_a_leaf_and_comes_back() {
        let panes = Panes {
            first: pane(&["a.md", "b.md"], 1),
            second: None,
        };
        let node = to_node(&panes);
        assert!(matches!(node, PaneNode::Leaf(_)));
        assert_eq!(from_node(&node), panes);
    }

    #[test]
    fn two_panes_round_trip_with_direction_and_ratio() {
        let panes = Panes {
            first: pane(&["a.md"], 0),
            second: Some((SplitDirection::Vertical, 0.3, pane(&["b.md", "c.md"], 1))),
        };
        let node = to_node(&panes);
        assert_eq!(from_node(&node), panes);
        let layout = to_window_layout(&panes, None);
        assert_eq!(layout.root, node);
    }

    #[test]
    fn a_deeper_tree_is_folded_into_two_panes_without_losing_a_tab() {
        let tree = PaneNode::Split {
            direction: SplitDirection::Horizontal,
            ratio: 0.5,
            first: Box::new(PaneNode::Leaf(pane(&["a.md"], 0))),
            second: Box::new(PaneNode::Split {
                direction: SplitDirection::Vertical,
                ratio: 0.9,
                first: Box::new(PaneNode::Leaf(pane(&["b.md"], 0))),
                second: Box::new(PaneNode::Leaf(pane(&["c.md", "d.md"], 1))),
            }),
        };
        let panes = from_node(&tree);
        assert_eq!(panes.first.tabs.len(), 1);
        let (direction, ratio, second) = panes.second.expect("a second pane");
        assert_eq!(direction, SplitDirection::Horizontal);
        assert_eq!(ratio, 0.5);
        let names: Vec<&str> = second.tabs.iter().map(|t| t.path.as_str()).collect();
        assert_eq!(names, ["b.md", "c.md", "d.md"]);
    }

    #[test]
    fn a_split_with_an_empty_side_is_no_split() {
        let tree = PaneNode::Split {
            direction: SplitDirection::Horizontal,
            ratio: 0.5,
            first: Box::new(PaneNode::Leaf(pane(&["a.md"], 0))),
            second: Box::new(PaneNode::Leaf(PaneLayout {
                tabs: Vec::new(),
                active: 0,
            })),
        };
        let panes = from_node(&tree);
        assert!(panes.second.is_none());
        assert_eq!(panes.first.tabs.len(), 1);
    }

    #[test]
    fn an_out_of_range_active_index_is_corrected() {
        let node = PaneNode::Leaf(pane(&["a.md", "b.md"], 9));
        assert_eq!(from_node(&node).first.active, 1);
        let empty = PaneNode::Leaf(PaneLayout {
            tabs: Vec::new(),
            active: 4,
        });
        assert_eq!(from_node(&empty).first.active, 0);
    }

    #[test]
    fn dragging_the_divider_moves_the_ratio_and_stays_in_range() {
        assert_eq!(ratio_from_drag(0.5, 100.0, 1000.0), 0.6);
        assert_eq!(ratio_from_drag(0.5, -250.0, 1000.0), 0.25);
        assert_eq!(ratio_from_drag(0.5, 5000.0, 1000.0), MAX_RATIO);
        assert_eq!(ratio_from_drag(0.5, -5000.0, 1000.0), MIN_RATIO);
        assert_eq!(ratio_from_drag(0.4, 50.0, 0.0), 0.4);
        assert_eq!(ratio_from_drag(0.4, f32::NAN, 800.0), 0.4);
    }

    #[test]
    fn closing_a_split_keeps_the_second_panes_active_tab_active() {
        assert_eq!(merged_active(3, 1), 4);
        assert_eq!(merged_active(0, 0), 0);
    }
}
