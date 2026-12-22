//! Graph interaction without window code (REQ-GRPH-4 to 8, 0.2.21).
//!
//! The window owns the events; this module owns the arithmetic: the viewport that pans and zooms, which
//! nodes and edges are on screen, which node is under the pointer, where the keyboard goes next, what a
//! click means with its modifiers, whether a change to the index needs a new layout at all, and the key
//! under which a layout is cached. Everything here is pure and is tested without a window.
//!
//! Screen coordinates are pixels from the top left of the map area, the same frame `Fit::to_view` uses.

use std::collections::BTreeSet;

use regolith_markdown_app_model::format_message;
use regolith_markdown_graph::{EdgeKind, GraphData};

/// The least zoom the map goes to. `[A]`.
pub const ZOOM_MIN: f32 = 0.2;
/// The most zoom the map goes to. `[A]`.
pub const ZOOM_MAX: f32 = 8.0;
/// Labels are hidden at or below this zoom and fully shown at `LABEL_FULL_ZOOM` (REQ-GRPH-5). `[A]`.
pub const LABEL_HIDDEN_ZOOM: f32 = 0.6;
/// Labels are fully shown at this zoom and above (REQ-GRPH-5). `[A]`.
pub const LABEL_FULL_ZOOM: f32 = 1.2;

/// Pan and zoom of the map. The zoom is about the centre of the map area; `pan_x` and `pan_y` move it after.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    /// The zoom factor, between `ZOOM_MIN` and `ZOOM_MAX`.
    pub zoom: f32,
    /// Pixels the map is moved right.
    pub pan_x: f32,
    /// Pixels the map is moved down.
    pub pan_y: f32,
}

impl Default for Viewport {
    fn default() -> Viewport {
        Viewport {
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
        }
    }
}

impl Viewport {
    /// A map point (in fit pixels) on screen.
    pub fn to_screen(&self, x: f32, y: f32, width: f32, height: f32) -> (f32, f32) {
        (
            (x - width / 2.0) * self.zoom + width / 2.0 + self.pan_x,
            (y - height / 2.0) * self.zoom + height / 2.0 + self.pan_y,
        )
    }

    /// A screen point back in fit pixels: the inverse of [`Viewport::to_screen`].
    pub fn to_map(&self, sx: f32, sy: f32, width: f32, height: f32) -> (f32, f32) {
        (
            (sx - width / 2.0 - self.pan_x) / self.zoom + width / 2.0,
            (sy - height / 2.0 - self.pan_y) / self.zoom + height / 2.0,
        )
    }

    /// Move the map by a screen distance.
    pub fn pan(&mut self, dx: f32, dy: f32) {
        self.pan_x += dx;
        self.pan_y += dy;
    }

    /// Zoom by `factor` (above 1 zooms in) and keep the point under the screen position `(sx, sy)` where it
    /// is. The zoom is clamped to `ZOOM_MIN` and `ZOOM_MAX`; a factor that changes nothing keeps the pan.
    pub fn zoom_at(&mut self, factor: f32, sx: f32, sy: f32, width: f32, height: f32) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let (mx, my) = self.to_map(sx, sy, width, height);
        self.zoom = (self.zoom * factor).clamp(ZOOM_MIN, ZOOM_MAX);
        // Choose the pan so that the same map point lands under the same screen point.
        self.pan_x = sx - ((mx - width / 2.0) * self.zoom + width / 2.0);
        self.pan_y = sy - ((my - height / 2.0) * self.zoom + height / 2.0);
    }
}

/// How opaque a label is at `zoom` (REQ-GRPH-5): 0 at or below `LABEL_HIDDEN_ZOOM`, 1 at or above
/// `LABEL_FULL_ZOOM`, linear between. A label that is zero is not drawn.
pub fn label_alpha(zoom: f32) -> f32 {
    ((zoom - LABEL_HIDDEN_ZOOM) / (LABEL_FULL_ZOOM - LABEL_HIDDEN_ZOOM)).clamp(0.0, 1.0)
}

/// The indices of the points inside a `width` by `height` view, grown by `pad` pixels on every side
/// (REQ-GRPH-5: only visible nodes are drawn). `pad` covers a node's radius so a half-visible node is kept.
pub fn visible_indices(points: &[(f32, f32)], width: f32, height: f32, pad: f32) -> Vec<usize> {
    points
        .iter()
        .enumerate()
        .filter(|(_, (x, y))| *x >= -pad && *y >= -pad && *x <= width + pad && *y <= height + pad)
        .map(|(i, _)| i)
        .collect()
}

/// Whether the segment from `a` to `b` may be on screen (REQ-GRPH-5). It is kept when its bounding box
/// meets the view. This keeps some edges that do not cross the view, never drops one that does `[A]`.
pub fn segment_may_be_visible(
    a: (f32, f32),
    b: (f32, f32),
    width: f32,
    height: f32,
    pad: f32,
) -> bool {
    let (min_x, max_x) = (a.0.min(b.0), a.0.max(b.0));
    let (min_y, max_y) = (a.1.min(b.1), a.1.max(b.1));
    max_x >= -pad && min_x <= width + pad && max_y >= -pad && min_y <= height + pad
}

/// The node under a screen point (REQ-GRPH-6): the nearest whose radius, plus `slop`, reaches the point.
/// `points` and `radii` are parallel. Ties go to the earlier node.
pub fn node_at(points: &[(f32, f32)], radii: &[f32], x: f32, y: f32, slop: f32) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (i, (&(px, py), &r)) in points.iter().zip(radii.iter()).enumerate() {
        let reach = r + slop;
        let d2 = (px - x) * (px - x) + (py - y) * (py - y);
        if d2 <= reach * reach && best.is_none_or(|(_, b)| d2 < b) {
            best = Some((i, d2));
        }
    }
    best.map(|(i, _)| i)
}

/// The ids one link away from `id`, in either direction, sorted and without duplicates. An id not in the
/// graph has none (REQ-GRPH-8: keyboard navigation moves between connected nodes).
pub fn connected_ids(data: &GraphData, id: &str) -> Vec<String> {
    let known: BTreeSet<&str> = data.nodes.iter().map(|n| n.id.as_str()).collect();
    if !known.contains(id) {
        return Vec::new();
    }
    let mut out: BTreeSet<String> = BTreeSet::new();
    for e in &data.edges {
        if e.from == id && known.contains(e.to.as_str()) {
            out.insert(e.to.clone());
        }
        if e.to == id && known.contains(e.from.as_str()) {
            out.insert(e.from.clone());
        }
    }
    out.into_iter().collect()
}

/// The next node to focus when the keyboard steps by `step` (REQ-GRPH-8). `neighbours` is the sorted list
/// from [`connected_ids`]. With no focus yet, a forward step gives the first and a backward step the last.
/// The step wraps. `None` when there is nothing to move to.
pub fn step_connected(neighbours: &[String], focus: Option<&str>, step: isize) -> Option<String> {
    if neighbours.is_empty() {
        return None;
    }
    let len = neighbours.len() as isize;
    let index = focus.and_then(|f| neighbours.iter().position(|n| n == f));
    let next = match index {
        Some(i) => (i as isize + step).rem_euclid(len),
        None if step >= 0 => 0,
        None => len - 1,
    };
    Some(neighbours[next as usize].clone())
}

/// What a click on a node does (REQ-GRPH-6). Ctrl or Cmd opens a new tab, Shift a split, Alt a new window,
/// and a plain click opens the note in the current place. `[A]` for the mapping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickAction {
    /// Open in the current tab.
    Open,
    /// Open in a new tab.
    NewTab,
    /// Open in a split.
    Split,
    /// Open in a new window.
    NewWindow,
}

/// The action for a click with these modifiers. Command (or Ctrl) takes precedence over Shift, which takes
/// precedence over Alt.
pub fn click_action(command: bool, shift: bool, alt: bool) -> ClickAction {
    if command {
        ClickAction::NewTab
    } else if shift {
        ClickAction::Split
    } else if alt {
        ClickAction::NewWindow
    } else {
        ClickAction::Open
    }
}

/// Whether two graphs have the same nodes and the same edges, with the same kinds. When they do, a layout
/// has nothing new to place and the window need not start one (REQ-GRPH-3, REQ-GRPH-4: a settled graph
/// does no work). Labels and tags are not compared: they do not change where a node sits.
pub fn same_structure(old: &GraphData, new: &GraphData) -> bool {
    let ids =
        |g: &GraphData| -> BTreeSet<String> { g.nodes.iter().map(|n| n.id.clone()).collect() };
    let edges = |g: &GraphData| -> BTreeSet<(String, String, u8)> {
        g.edges
            .iter()
            .map(|e| (e.from.clone(), e.to.clone(), kind_code(e.kind)))
            .collect()
    };
    ids(old) == ids(new) && edges(old) == edges(new)
}

fn kind_code(kind: EdgeKind) -> u8 {
    match kind {
        EdgeKind::Wikilink => 0,
        EdgeKind::Markdown => 1,
        EdgeKind::Embed => 2,
    }
}

/// The nodes a change added and removed, each sorted (REQ-GRPH-4). The layout keeps the position of every
/// node that stays, so only these need a place.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct NodeChanges {
    /// Ids in the new graph but not the old.
    pub added: Vec<String>,
    /// Ids in the old graph but not the new.
    pub removed: Vec<String>,
}

/// The node changes from `old` to `new`.
pub fn node_changes(old: &GraphData, new: &GraphData) -> NodeChanges {
    let before: BTreeSet<&str> = old.nodes.iter().map(|n| n.id.as_str()).collect();
    let after: BTreeSet<&str> = new.nodes.iter().map(|n| n.id.as_str()).collect();
    NodeChanges {
        added: after.difference(&before).map(|s| s.to_string()).collect(),
        removed: before.difference(&after).map(|s| s.to_string()).collect(),
    }
}

/// The text a node is announced with (REQ-GRPH-8: its name and its degree). `template` is the catalog
/// message with `{name}` and `{n}`, so the wording stays translatable.
pub fn node_description(template: &str, label: &str, degree: usize) -> String {
    let n = degree.to_string();
    format_message(template, &[("name", label), ("n", n.as_str())])
}

/// Raise this when the layout's forces change.
const LAYOUT_RULES: u8 = 2;

/// A key for the cached layout of a graph (REQ-GRPH-7): 16 lowercase hex digits of an FNV-1a hash of the
/// sorted node ids and edges. The same graph gives the same key whatever order it was built in, and any
/// change to the nodes or edges gives a new one. `LAYOUT_RULES` is part of it, so a layout made by older rules
/// is not used again. Labels and tags are not part of it: the cache holds
/// positions, which they do not change.
pub fn layout_cache_key(data: &GraphData) -> String {
    let mut ids: Vec<&str> = data.nodes.iter().map(|n| n.id.as_str()).collect();
    ids.sort_unstable();
    let mut edges: Vec<String> = data
        .edges
        .iter()
        .map(|e| format!("{}\u{1f}{}\u{1f}{}", e.from, e.to, kind_code(e.kind)))
        .collect();
    edges.sort_unstable();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for b in bytes {
            hash ^= *b as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    feed(&[LAYOUT_RULES, 0x1c]);
    for id in &ids {
        feed(id.as_bytes());
        feed(&[0x1e]);
    }
    feed(&[0x1d]);
    for edge in &edges {
        feed(edge.as_bytes());
        feed(&[0x1e]);
    }
    format!("{hash:016x}")
}

/// Where a cached layout lives, relative to the vault root (REQ-GRPH-7). It is derived data under
/// `.regolith/cache/`, so deleting it is always safe.
pub fn layout_cache_rel_path(key: &str) -> String {
    format!(".regolith/cache/graph/{key}.positions")
}

#[cfg(test)]
mod tests {
    use super::*;
    use regolith_markdown_graph::{Edge, Node, NodeKind};

    fn note(id: &str) -> Node {
        Node {
            id: id.to_string(),
            kind: NodeKind::Note,
            label: id.to_string(),
            tags: Vec::new(),
        }
    }

    fn edge(from: &str, to: &str) -> Edge {
        Edge {
            from: from.to_string(),
            to: to.to_string(),
            kind: EdgeKind::Wikilink,
        }
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let mut v = Viewport::default();
        v.pan(30.0, -12.0);
        let before = v.to_map(200.0, 120.0, 400.0, 300.0);
        v.zoom_at(2.0, 200.0, 120.0, 400.0, 300.0);
        let after = v.to_screen(before.0, before.1, 400.0, 300.0);
        assert!((after.0 - 200.0).abs() < 1e-3 && (after.1 - 120.0).abs() < 1e-3);
        assert_eq!(v.zoom, 2.0);
    }

    #[test]
    fn zoom_is_clamped_and_bad_factors_change_nothing() {
        let mut v = Viewport::default();
        v.zoom_at(1000.0, 0.0, 0.0, 100.0, 100.0);
        assert_eq!(v.zoom, ZOOM_MAX);
        v.zoom_at(0.0, 0.0, 0.0, 100.0, 100.0);
        v.zoom_at(f32::NAN, 0.0, 0.0, 100.0, 100.0);
        assert_eq!(v.zoom, ZOOM_MAX);
        v.zoom_at(1e-9, 0.0, 0.0, 100.0, 100.0);
        assert_eq!(v.zoom, ZOOM_MIN);
    }

    #[test]
    fn screen_and_map_are_inverses() {
        let v = Viewport {
            zoom: 1.7,
            pan_x: -20.0,
            pan_y: 9.0,
        };
        let (sx, sy) = v.to_screen(33.0, 77.0, 300.0, 200.0);
        let (mx, my) = v.to_map(sx, sy, 300.0, 200.0);
        assert!((mx - 33.0).abs() < 1e-3 && (my - 77.0).abs() < 1e-3);
    }

    #[test]
    fn labels_fade_between_the_two_zoom_levels() {
        assert_eq!(label_alpha(0.5), 0.0);
        assert_eq!(label_alpha(LABEL_HIDDEN_ZOOM), 0.0);
        assert_eq!(label_alpha(LABEL_FULL_ZOOM), 1.0);
        assert_eq!(label_alpha(4.0), 1.0);
        let mid = label_alpha((LABEL_HIDDEN_ZOOM + LABEL_FULL_ZOOM) / 2.0);
        assert!((mid - 0.5).abs() < 1e-5);
    }

    #[test]
    fn only_points_near_the_view_are_kept() {
        let pts = [(10.0, 10.0), (-500.0, 10.0), (50.0, 50.0), (400.0, 400.0)];
        assert_eq!(visible_indices(&pts, 100.0, 100.0, 0.0), vec![0, 2]);
        assert_eq!(visible_indices(&pts, 100.0, 100.0, 600.0), vec![0, 1, 2, 3]);
    }

    #[test]
    fn an_edge_crossing_the_view_is_kept_even_with_both_ends_outside() {
        assert!(segment_may_be_visible(
            (-50.0, 50.0),
            (150.0, 50.0),
            100.0,
            100.0,
            0.0
        ));
        assert!(!segment_may_be_visible(
            (-50.0, -50.0),
            (-10.0, -10.0),
            100.0,
            100.0,
            0.0
        ));
    }

    #[test]
    fn the_nearest_node_under_the_pointer_wins() {
        let pts = [(10.0, 10.0), (14.0, 10.0)];
        let radii = [5.0, 5.0];
        assert_eq!(node_at(&pts, &radii, 13.0, 10.0, 0.0), Some(1));
        assert_eq!(node_at(&pts, &radii, 10.0, 10.0, 0.0), Some(0));
        assert_eq!(node_at(&pts, &radii, 80.0, 80.0, 2.0), None);
        assert_eq!(
            node_at(&pts, &radii, 20.0, 10.0, 2.0),
            Some(1),
            "slop widens the target"
        );
    }

    #[test]
    fn keyboard_steps_move_through_the_connected_nodes_and_wrap() {
        let data = GraphData {
            nodes: vec![note("a"), note("b"), note("c"), note("d")],
            edges: vec![edge("a", "c"), edge("d", "a"), edge("a", "zz")],
        };
        let neighbours = connected_ids(&data, "a");
        assert_eq!(
            neighbours,
            vec!["c".to_string(), "d".to_string()],
            "zz is not a node"
        );
        assert_eq!(step_connected(&neighbours, None, 1).as_deref(), Some("c"));
        assert_eq!(step_connected(&neighbours, None, -1).as_deref(), Some("d"));
        assert_eq!(
            step_connected(&neighbours, Some("c"), 1).as_deref(),
            Some("d")
        );
        assert_eq!(
            step_connected(&neighbours, Some("d"), 1).as_deref(),
            Some("c"),
            "wraps"
        );
        assert_eq!(
            connected_ids(&data, "b"),
            Vec::<String>::new(),
            "b has no links"
        );
        assert_eq!(step_connected(&[], None, 1), None);
    }

    #[test]
    fn clicks_open_where_the_modifiers_say() {
        assert_eq!(click_action(false, false, false), ClickAction::Open);
        assert_eq!(click_action(true, false, false), ClickAction::NewTab);
        assert_eq!(click_action(false, true, false), ClickAction::Split);
        assert_eq!(click_action(false, false, true), ClickAction::NewWindow);
        assert_eq!(
            click_action(true, true, true),
            ClickAction::NewTab,
            "command wins"
        );
    }

    #[test]
    fn a_change_in_position_only_data_is_not_a_structural_change() {
        let a = GraphData {
            nodes: vec![note("a"), note("b")],
            edges: vec![edge("a", "b")],
        };
        let mut b = a.clone();
        b.nodes[0].label = "renamed".to_string();
        assert!(same_structure(&a, &b));
        let c = GraphData {
            nodes: vec![note("a"), note("b")],
            edges: vec![],
        };
        assert!(!same_structure(&a, &c));
    }

    #[test]
    fn node_changes_list_what_was_added_and_removed() {
        let old = GraphData {
            nodes: vec![note("a"), note("b")],
            edges: vec![],
        };
        let new = GraphData {
            nodes: vec![note("b"), note("c")],
            edges: vec![],
        };
        let c = node_changes(&old, &new);
        assert_eq!(c.added, vec!["c".to_string()]);
        assert_eq!(c.removed, vec!["a".to_string()]);
    }

    #[test]
    fn the_announcement_uses_the_template_and_the_degree() {
        assert_eq!(
            node_description("{name}, {n} links", "Ideas", 3),
            "Ideas, 3 links"
        );
    }

    #[test]
    fn the_cache_key_ignores_order_and_changes_with_structure() {
        let a = GraphData {
            nodes: vec![note("a"), note("b")],
            edges: vec![edge("a", "b")],
        };
        let b = GraphData {
            nodes: vec![note("b"), note("a")],
            edges: vec![edge("a", "b")],
        };
        assert_eq!(layout_cache_key(&a), layout_cache_key(&b));
        let c = GraphData {
            nodes: vec![note("a"), note("b")],
            edges: vec![edge("b", "a")],
        };
        assert_ne!(
            layout_cache_key(&a),
            layout_cache_key(&c),
            "the direction of a link matters"
        );
        assert_eq!(layout_cache_key(&a).len(), 16);
        assert_eq!(
            layout_cache_rel_path(&layout_cache_key(&a)),
            format!(".regolith/cache/graph/{}.positions", layout_cache_key(&a))
        );
    }
}
