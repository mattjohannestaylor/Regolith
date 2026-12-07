//! The graph view's data and geometry (REQ-GRPH-1 to 8), with no window code: the graph built from the
//! index's notes and links, the default view that keeps notes and the links between them, and the fit of
//! layout positions into a view. The window draws the result.

use std::collections::HashSet;

use regolith_markdown_app_model::{CommandSpec, EnabledWhen};
use regolith_markdown_graph::{
    Direction, Edge, EdgeKind, GraphData, Node, NodeKind, Point, Positions,
};
use regolith_markdown_syntax::LinkKind;

/// The command that shows the local graph of the open note (REQ-GRPH-2, REQ-CMD-1).
pub const LOCAL_GRAPH_COMMAND: &str = "graph.local";
/// The deepest a local graph reaches. `[A]`.
pub const MAX_DEPTH: u32 = 4;

/// The local-graph command: enabled while a note is open, bound to `Mod+Alt+G`.
pub fn local_graph_command_spec() -> CommandSpec {
    CommandSpec {
        id: LOCAL_GRAPH_COMMAND.to_string(),
        label: "Local graph".to_string(),
        default_binding: Some("Mod+Alt+G".to_string()),
        enabled_when: EnabledWhen {
            requires: vec!["note.open".to_string()],
            excludes: Vec::new(),
        },
    }
}

/// The largest scale a view zooms to, so a small graph does not fill the view with one circle.
const MAX_SCALE: f32 = 4.0;

/// A rectangle in map pixels, used to keep graph labels from overlapping (owner item 3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LabelRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl LabelRect {
    /// Whether two label boxes overlap. A one-pixel gap keeps neighbouring labels from touching.
    pub fn intersects(self, other: Self) -> bool {
        self.x < other.x + other.w + 1.0
            && other.x < self.x + self.w + 1.0
            && self.y < other.y + other.h + 1.0
            && other.y < self.y + self.h + 1.0
    }
}

/// Places as many labels as possible without overlap (owner item 3, SURF-5, D260). For every label four positions are
/// tried — right, left, above and below the node — and the first free one is used; a label that cannot fit is
/// omitted. Every node's circle is an obstacle no label may cover, labels
/// are placed in `order` (the caller passes the most-linked nodes first, so their labels win a crowded spot), and
/// a label that would leave `bounds` (`width`, `height` of the map) is tried at its other positions, then dropped.
/// The result is indexed like `nodes`.
pub fn place_labels_ranked(
    nodes: &[(f32, f32, f32)],
    widths: &[f32],
    height: f32,
    order: &[usize],
    bounds: (f32, f32),
) -> Vec<Option<LabelRect>> {
    let mut placed: Vec<LabelRect> = nodes
        .iter()
        .map(|&(x, y, r)| LabelRect {
            x: x - r,
            y: y - r,
            w: 2.0 * r,
            h: 2.0 * r,
        })
        .collect();
    let inside = |rect: &LabelRect| {
        rect.x >= 0.0 && rect.y >= 0.0 && rect.x + rect.w <= bounds.0 && rect.y + rect.h <= bounds.1
    };
    let mut out = vec![None; nodes.len()];
    for &i in order {
        let Some(&(x, y, r)) = nodes.get(i) else {
            continue;
        };
        let w = widths.get(i).copied().unwrap_or(60.0).max(1.0);
        let gap = r + 5.0;
        let candidates = [
            LabelRect {
                x: x + gap,
                y: y - height / 2.0,
                w,
                h: height,
            },
            LabelRect {
                x: x - gap - w,
                y: y - height / 2.0,
                w,
                h: height,
            },
            LabelRect {
                x: x - w / 2.0,
                y: y - gap - height,
                w,
                h: height,
            },
            LabelRect {
                x: x - w / 2.0,
                y: y + gap,
                w,
                h: height,
            },
        ];
        let choice = candidates
            .into_iter()
            .find(|rect| inside(rect) && !placed.iter().any(|other| rect.intersects(*other)));
        if let Some(rect) = choice {
            placed.push(rect);
            out[i] = Some(rect);
        }
    }
    out
}

/// Pushes nodes that the force layout left too close apart, so circles in a dense cluster never merge into a blob
/// (owner item 3). A few bounded relaxation passes are enough; the operation is deterministic and never moves a
/// node more than the overlap it is resolving.
pub fn separate_positions(positions: &mut Positions, min_distance: f32, passes: usize) {
    for _ in 0..passes {
        let mut moved = false;
        for i in 0..positions.len() {
            for j in i + 1..positions.len() {
                let (a, b) = (positions[i].1, positions[j].1);
                let mut dx = a.x - b.x;
                let mut dy = a.y - b.y;
                let mut d = dx.hypot(dy);
                if d >= min_distance {
                    continue;
                }
                if d < 1e-3 {
                    // Coincident nodes: separate them along a deterministic axis derived from their indices.
                    dx = (i % 3) as f32 - 1.0 + 0.1;
                    dy = (j % 3) as f32 - 1.0 + 0.2;
                    d = dx.hypot(dy);
                }
                let push = (min_distance - d) / 2.0;
                let (ux, uy) = (dx / d, dy / d);
                positions[i].1.x += ux * push;
                positions[i].1.y += uy * push;
                positions[j].1.x -= ux * push;
                positions[j].1.y -= uy * push;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
}

/// Keeps node circles from merging in screen pixels, whatever the layout scale. `points` and `radii` are parallel;
/// each point is moved only far enough to leave a four-pixel gap from its neighbour. Deterministic and bounded, so
/// a dense hub stays readable without jitter (owner item 3).
pub fn separate_screen_positions(points: &mut [(f32, f32)], radii: &[f32], passes: usize) {
    for _ in 0..passes {
        let mut moved = false;
        for i in 0..points.len() {
            for j in i + 1..points.len() {
                let (ri, rj) = (
                    radii.get(i).copied().unwrap_or(5.0),
                    radii.get(j).copied().unwrap_or(5.0),
                );
                let need = ri + rj + 12.0;
                let mut dx = points[i].0 - points[j].0;
                let mut dy = points[i].1 - points[j].1;
                let mut d = dx.hypot(dy);
                if d >= need {
                    continue;
                }
                if d < 1e-3 {
                    dx = (i % 3) as f32 - 1.0 + 0.1;
                    dy = (j % 3) as f32 - 1.0 + 0.2;
                    d = dx.hypot(dy);
                }
                let push = (need - d) / 2.0;
                let (ux, uy) = (dx / d, dy / d);
                points[i].0 += ux * push;
                points[i].1 += uy * push;
                points[j].0 -= ux * push;
                points[j].1 -= uy * push;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
}

/// One note as the graph needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteEntry {
    /// The note's path in the vault; its node id.
    pub path: String,
    /// The title the index uses; the node's label.
    pub title: String,
    /// The note's tags, without `#`.
    pub tags: Vec<String>,
    /// The links the note contains.
    pub links: Vec<LinkTo>,
}

/// One link out of a note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkTo {
    /// The path the link resolves to, or `None` when it does not resolve.
    pub target: Option<String>,
    /// The target as the note writes it. It labels a ghost node.
    pub target_text: String,
    /// How the link is written.
    pub kind: LinkKind,
}

fn edge_kind(kind: LinkKind) -> EdgeKind {
    match kind {
        LinkKind::Wikilink => EdgeKind::Wikilink,
        LinkKind::Markdown => EdgeKind::Markdown,
        LinkKind::Embed => EdgeKind::Embed,
    }
}

fn file_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

/// The graph of the vault: a node for every note, one for each resolved link target that is not a note
/// (an attachment), and a ghost for each link that does not resolve. Edges run from the note that holds
/// the link to its target. A link from a note to itself is not drawn.
pub fn graph_from_notes(notes: &[NoteEntry]) -> GraphData {
    let note_paths: HashSet<&str> = notes.iter().map(|n| n.path.as_str()).collect();
    let mut seen: HashSet<String> = notes.iter().map(|n| n.path.clone()).collect();
    let mut nodes: Vec<Node> = notes
        .iter()
        .map(|n| Node {
            id: n.path.clone(),
            kind: NodeKind::Note,
            label: n.title.clone(),
            tags: n.tags.clone(),
        })
        .collect();
    let mut edges = Vec::new();
    for note in notes {
        for link in &note.links {
            let to = match &link.target {
                Some(target) if note_paths.contains(target.as_str()) => target.clone(),
                Some(target) => {
                    if seen.insert(target.clone()) {
                        nodes.push(Node {
                            id: target.clone(),
                            kind: NodeKind::Attachment,
                            label: file_name(target),
                            tags: Vec::new(),
                        });
                    }
                    target.clone()
                }
                None => {
                    let id = format!("ghost:{}", link.target_text);
                    if seen.insert(id.clone()) {
                        nodes.push(Node {
                            id: id.clone(),
                            kind: NodeKind::Ghost,
                            label: link.target_text.clone(),
                            tags: Vec::new(),
                        });
                    }
                    id
                }
            };
            if to != note.path {
                edges.push(Edge {
                    from: note.path.clone(),
                    to,
                    kind: edge_kind(link.kind),
                });
            }
        }
    }
    GraphData { nodes, edges }
}

/// The default view (REQ-GRPH-1): the notes and the links between them. Attachment and ghost nodes, and the
/// edges that touch them, are left out.
#[cfg_attr(not(test), allow(dead_code))] // the window does not use it yet; the tests do
pub fn default_view(data: &GraphData) -> GraphData {
    let nodes: Vec<Node> = data
        .nodes
        .iter()
        .filter(|n| n.kind == NodeKind::Note)
        .cloned()
        .collect();
    let kept: HashSet<String> = nodes.iter().map(|n| n.id.clone()).collect();
    let edges: Vec<Edge> = data
        .edges
        .iter()
        .filter(|e| kept.contains(&e.from) && kept.contains(&e.to))
        .cloned()
        .collect();
    GraphData { nodes, edges }
}

/// Which notes the graph shows (REQ-GRPH-2): the whole vault, or the notes within some links of one note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scope {
    /// The whole vault, in the default view.
    Global,
    /// The neighbourhood of `centre`: `depth` steps along links in `direction`. `[A]` the window starts at
    /// depth 1 in both directions.
    Local {
        /// The note at the centre; the open note when the view was started.
        centre: String,
        /// How many steps out from the centre.
        depth: u32,
        /// Which links to follow at each step.
        direction: Direction,
        /// Whether the centre stays where it is when another note opens (REQ-GRPH-2).
        pinned: bool,
    },
}

/// The notes reached from `centre` in at most `depth` steps along links in `direction`, with the edges
/// between them. Depth 0 is the centre alone. A missing centre gives an empty graph.
pub fn local_view(data: &GraphData, centre: &str, depth: u32, direction: Direction) -> GraphData {
    if !data.nodes.iter().any(|n| n.id == centre) {
        return GraphData::default();
    }
    let mut reached: HashSet<String> = HashSet::from([centre.to_string()]);
    let mut frontier = vec![centre.to_string()];
    for _ in 0..depth {
        let mut next = Vec::new();
        for id in &frontier {
            for e in &data.edges {
                let step = match direction {
                    Direction::Outgoing if e.from == *id => Some(&e.to),
                    Direction::Incoming if e.to == *id => Some(&e.from),
                    Direction::Both if e.from == *id => Some(&e.to),
                    Direction::Both if e.to == *id => Some(&e.from),
                    _ => None,
                };
                if let Some(other) = step
                    && reached.insert(other.clone())
                {
                    next.push(other.clone());
                }
            }
        }
        if next.is_empty() {
            break;
        }
        frontier = next;
    }
    let nodes: Vec<Node> = data
        .nodes
        .iter()
        .filter(|n| reached.contains(&n.id))
        .cloned()
        .collect();
    let edges: Vec<Edge> = data
        .edges
        .iter()
        .filter(|e| reached.contains(&e.from) && reached.contains(&e.to))
        .cloned()
        .collect();
    GraphData { nodes, edges }
}

/// Where a layout lands in a view: the centre of the layout, the scale, and the view's half size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    centre: Point,
    scale: f32,
    half_width: f32,
    half_height: f32,
}

/// Fits the layout positions into a view `width` by `height` pixels, leaving `margin` pixels around them.
/// The scale is the largest that keeps every node inside, capped at `MAX_SCALE`.
pub fn fit(positions: &Positions, width: f32, height: f32, margin: f32) -> Fit {
    let (half_width, half_height) = (width / 2.0, height / 2.0);
    let mut lo = (f32::INFINITY, f32::INFINITY);
    let mut hi = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    for (_, p) in positions {
        lo = (lo.0.min(p.x), lo.1.min(p.y));
        hi = (hi.0.max(p.x), hi.1.max(p.y));
    }
    if positions.is_empty() || !lo.0.is_finite() || !lo.1.is_finite() {
        return Fit {
            centre: Point { x: 0.0, y: 0.0 },
            scale: 1.0,
            half_width,
            half_height,
        };
    }
    let span_x = (hi.0 - lo.0).max(1.0);
    let span_y = (hi.1 - lo.1).max(1.0);
    let usable_x = (width - 2.0 * margin).max(1.0);
    let usable_y = (height - 2.0 * margin).max(1.0);
    let scale = (usable_x / span_x).min(usable_y / span_y).min(MAX_SCALE);
    Fit {
        centre: Point {
            x: (lo.0 + hi.0) / 2.0,
            y: (lo.1 + hi.1) / 2.0,
        },
        scale,
        half_width,
        half_height,
    }
}

impl Fit {
    /// Pixels per layout unit at zoom 1 (REQ-GRPH-6: a drag moves a node by pixels divided by this).
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// The view position of a layout point, in pixels from the view's top left.
    pub fn to_view(self, p: Point) -> (f32, f32) {
        (
            (p.x - self.centre.x) * self.scale + self.half_width,
            (p.y - self.centre.y) * self.scale + self.half_height,
        )
    }

    /// The layout point under a view position: the inverse of `to_view`.
    #[cfg_attr(not(test), allow(dead_code))] // the window does not use it yet; the tests do
    pub fn to_layout(self, x: f32, y: f32) -> Point {
        Point {
            x: (x - self.half_width) / self.scale + self.centre.x,
            y: (y - self.half_height) / self.scale + self.centre.y,
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn d260_ranked_labels_avoid_circles_and_each_other_and_stay_inside() {
        // Two nodes 30 px apart on a row. The first label's right-hand spot would cover the second node's circle and
        // its left-hand spot leaves the map, so it goes above; the second label then takes a spot free of both.
        let nodes = [(50.0, 50.0, 6.0), (80.0, 50.0, 6.0), (195.0, 50.0, 6.0)];
        let widths = [40.0, 40.0, 40.0];
        let out = super::place_labels_ranked(&nodes, &widths, 20.0, &[0, 1, 2], (200.0, 100.0));
        let a = out[0].expect("the first label is placed");
        assert_eq!((a.x, a.y, a.w), (30.0, 19.0, 40.0));
        let b = out[1].expect("the second label is placed somewhere free");
        assert!(!b.intersects(a));
        for (k, &(x, y, r)) in nodes.iter().enumerate() {
            let circle = super::LabelRect {
                x: x - r,
                y: y - r,
                w: 2.0 * r,
                h: 2.0 * r,
            };
            for (j, rect) in out.iter().enumerate() {
                if let Some(rect) = rect {
                    assert!(
                        j == k || !rect.intersects(circle),
                        "label {j} covers node {k}"
                    );
                }
            }
        }
        // The node at the right edge puts its label on the left, inside the map.
        let c = out[2].expect("placed");
        assert!(c.x + c.w <= 200.0);
    }

    use super::*;

    #[test]
    fn overlapping_labels_are_skipped_and_the_rest_are_placed() {
        // Two nodes almost on top of each other: only one of their labels can be drawn.
        let nodes = [
            (100.0, 100.0, 6.0),
            (104.0, 100.0, 6.0),
            (400.0, 200.0, 6.0),
        ];
        let widths = [80.0, 80.0, 80.0];
        let placed = place_labels_ranked(&nodes, &widths, 16.0, &[0, 1, 2], (1000.0, 1000.0));
        assert!(
            placed[2].is_some(),
            "the isolated node's label must always be drawn"
        );
        let boxes: Vec<LabelRect> = placed.into_iter().flatten().collect();
        for (i, a) in boxes.iter().enumerate() {
            for b in boxes.iter().skip(i + 1) {
                assert!(!a.intersects(*b), "{a:?} overlaps {b:?}");
            }
        }
    }

    #[test]
    fn separate_screen_positions_gives_every_circle_its_own_space() {
        let mut points = [(500.0_f32, 300.0_f32); 8];
        let radii = [8.0_f32; 8];
        separate_screen_positions(&mut points, &radii, 60);
        for i in 0..points.len() {
            for j in i + 1..points.len() {
                let d = (points[i].0 - points[j].0).hypot(points[i].1 - points[j].1);
                assert!(d >= 19.9, "circles {i} and {j} are still {d:.1} px apart");
            }
        }
    }

    #[test]
    fn separate_positions_pushes_a_collapsed_cluster_apart() {
        let mut positions: Positions = ["a", "b", "c"]
            .into_iter()
            .map(|id| (id.to_string(), Point { x: 0.0, y: 0.0 }))
            .collect();
        separate_positions(&mut positions, 24.0, 12);
        for i in 0..positions.len() {
            for j in i + 1..positions.len() {
                let a = positions[i].1;
                let b = positions[j].1;
                assert!(
                    (a.x - b.x).hypot(a.y - b.y) >= 23.9,
                    "{} and {} are still on top of each other",
                    positions[i].0,
                    positions[j].0
                );
            }
        }
    }

    fn link(target: Option<&str>, text: &str, kind: LinkKind) -> LinkTo {
        LinkTo {
            target: target.map(str::to_string),
            target_text: text.to_string(),
            kind,
        }
    }

    fn sample() -> Vec<NoteEntry> {
        vec![
            NoteEntry {
                path: "a.md".into(),
                title: "A".into(),
                tags: vec!["x".into()],
                links: vec![
                    link(Some("b.md"), "b", LinkKind::Wikilink),
                    link(Some("pic.png"), "pic.png", LinkKind::Embed),
                    link(None, "Missing", LinkKind::Wikilink),
                ],
            },
            NoteEntry {
                path: "b.md".into(),
                title: "B".into(),
                tags: Vec::new(),
                links: vec![link(Some("a.md"), "a", LinkKind::Markdown)],
            },
        ]
    }

    #[test]
    fn req_grph_1_the_graph_has_a_node_per_note_and_ghost_and_attachment_nodes_for_what_links_point_at()
     {
        let data = graph_from_notes(&sample());
        let kinds: Vec<(&str, NodeKind)> =
            data.nodes.iter().map(|n| (n.id.as_str(), n.kind)).collect();
        assert_eq!(
            kinds,
            vec![
                ("a.md", NodeKind::Note),
                ("b.md", NodeKind::Note),
                ("pic.png", NodeKind::Attachment),
                ("ghost:Missing", NodeKind::Ghost),
            ]
        );
        assert_eq!(
            data.edges.len(),
            4,
            "a to b, a to the picture, a to the ghost, b to a"
        );
        assert_eq!(data.nodes[0].tags, vec!["x".to_string()]);
    }

    #[test]
    fn req_grph_1_the_default_view_keeps_notes_and_the_links_between_them() {
        let data = default_view(&graph_from_notes(&sample()));
        let ids: Vec<&str> = data.nodes.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, vec!["a.md", "b.md"]);
        assert_eq!(data.edges.len(), 2);
    }

    #[test]
    fn a_note_linking_to_itself_draws_no_edge() {
        let notes = vec![NoteEntry {
            path: "a.md".into(),
            title: "A".into(),
            tags: Vec::new(),
            links: vec![link(Some("a.md"), "a", LinkKind::Wikilink)],
        }];
        assert!(graph_from_notes(&notes).edges.is_empty());
    }

    #[test]
    fn fit_centres_the_layout_and_the_scale_keeps_it_inside_the_view() {
        let positions: Positions = vec![
            ("a".to_string(), Point { x: -10.0, y: -10.0 }),
            ("b".to_string(), Point { x: 10.0, y: 10.0 }),
        ];
        let f = fit(&positions, 200.0, 40.0, 0.0);
        // 20 units across 40 pixels high is the tighter constraint: a scale of 2, under the cap.
        assert_eq!(f.scale(), 2.0);
        assert_eq!(f.to_view(Point { x: 0.0, y: 0.0 }), (100.0, 20.0));
        assert_eq!(f.to_view(Point { x: 10.0, y: 10.0 }), (120.0, 40.0));
        let back = f.to_layout(120.0, 40.0);
        assert!((back.x - 10.0).abs() < 1e-4 && (back.y - 10.0).abs() < 1e-4);
        // In a roomy view the scale stops at MAX_SCALE instead of growing to 5.
        let roomy = fit(&positions, 200.0, 100.0, 0.0);
        assert_eq!(roomy.scale(), MAX_SCALE);
        assert_eq!(roomy.to_view(Point { x: 10.0, y: 10.0 }), (140.0, 90.0));
    }

    fn chain() -> GraphData {
        let note = |id: &str| Node {
            id: id.to_string(),
            kind: NodeKind::Note,
            label: id.to_string(),
            tags: Vec::new(),
        };
        let edge = |from: &str, to: &str| Edge {
            from: from.to_string(),
            to: to.to_string(),
            kind: EdgeKind::Wikilink,
        };
        // a links to b; c links to a; b links to d.
        GraphData {
            nodes: vec![note("a"), note("b"), note("c"), note("d")],
            edges: vec![edge("a", "b"), edge("c", "a"), edge("b", "d")],
        }
    }

    fn ids(data: &GraphData) -> Vec<&str> {
        let mut out: Vec<&str> = data.nodes.iter().map(|n| n.id.as_str()).collect();
        out.sort();
        out
    }

    #[test]
    fn req_grph_2_depth_one_in_both_directions_keeps_the_neighbours() {
        let d = local_view(&chain(), "a", 1, Direction::Both);
        assert_eq!(ids(&d), vec!["a", "b", "c"]);
        assert_eq!(d.edges.len(), 2);
    }

    #[test]
    fn req_grph_2_depth_two_reaches_the_next_ring() {
        let d = local_view(&chain(), "a", 2, Direction::Both);
        assert_eq!(ids(&d), vec!["a", "b", "c", "d"]);
    }

    #[test]
    fn req_grph_2_outgoing_and_incoming_follow_only_their_way() {
        assert_eq!(
            ids(&local_view(&chain(), "a", 1, Direction::Outgoing)),
            vec!["a", "b"]
        );
        assert_eq!(
            ids(&local_view(&chain(), "a", 1, Direction::Incoming)),
            vec!["a", "c"]
        );
    }

    #[test]
    fn req_grph_2_depth_zero_is_the_centre_alone_and_a_missing_centre_is_empty() {
        assert_eq!(
            ids(&local_view(&chain(), "a", 0, Direction::Both)),
            vec!["a"]
        );
        assert!(
            local_view(&chain(), "zz", 1, Direction::Both)
                .nodes
                .is_empty()
        );
    }

    #[test]
    fn req_grph_2_the_local_graph_command_needs_an_open_note_and_has_a_binding() {
        let spec = local_graph_command_spec();
        assert_eq!(spec.id, LOCAL_GRAPH_COMMAND);
        assert_eq!(spec.enabled_when.requires, vec!["note.open".to_string()]);
        assert_eq!(spec.default_binding.as_deref(), Some("Mod+Alt+G"));
    }

    #[test]
    fn fit_of_nothing_is_the_centre_of_the_view() {
        let f = fit(&Vec::new(), 300.0, 200.0, 10.0);
        assert_eq!(f.to_view(Point { x: 0.0, y: 0.0 }), (150.0, 100.0));
    }
}
