//! The pure side of splits and saved layout (REQ-WIN-5, REQ-WIN-6, AC-WIN-5, D99). No gpui: the window keeps up to
//! two panes in its centre column, and this module converts between that and the workspace's `PaneNode` tree, so the
//! conversion is tested without a window.
//!
//! The window never builds more than two panes. A saved tree with more leaves is folded: the first leaf is the first
//! pane, and the tabs of every other leaf follow in the second, in order, so no tab is lost.

use regolith_markdown_workspace::{Geometry, PaneLayout, PaneNode, SplitDirection, WindowLayout};

/// A pane may take at most this share of the column, and at least `1 - MAX_RATIO`.
pub const MIN_RATIO: f32 = 0.15;
pub const MAX_RATIO: f32 = 0.85;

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
