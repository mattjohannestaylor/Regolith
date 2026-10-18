//! The `graph` interface contract (task G0-5; REQ-GRPH-1 to REQ-GRPH-4 and REQ-GRPH-7). A compiling
//! sketch; prose and rationale are in `docs/contributor/interfaces/graph.md`.
//!
//! `graph` is headless and has no workspace dependencies (section 4.2): it takes a node list and an
//! edge list (the application builds them from `index`), and gives back filtered subgraphs, local
//! graphs and a force-directed layout. It never reads or writes a note (INV-NOWRITE). Drawing,
//! panning and zooming are `app-ui`; this crate answers "which nodes, where, and which one is under
//! this point".
//!
//! Node ids are strings. By convention (not enforced here) a note or attachment id is its vault
//! path, a tag is `#name` and an unresolved link is `?target`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// What a node stands for (REQ-GRPH-1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NodeKind {
    /// A note. Always part of the graph.
    Note,
    /// An attachment (image, PDF). Optional.
    Attachment,
    /// A tag. Optional.
    Tag,
    /// A link target that does not exist (a ghost). Optional.
    Ghost,
}

/// One node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// Unique id.
    pub id: String,
    /// What it is.
    pub kind: NodeKind,
    /// Text shown and searched.
    pub label: String,
    /// Tags of a note, without `#`. Used by the tag filter.
    pub tags: Vec<String>,
}

/// The kind of link behind an edge (REQ-GRPH-1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EdgeKind {
    /// `[[target]]`.
    Wikilink,
    /// `[text](target)`.
    Markdown,
    /// `![[target]]` or `![alt](target)`.
    Embed,
}

/// A directed edge from the note that links to the target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edge {
    /// Source node id.
    pub from: String,
    /// Target node id.
    pub to: String,
    /// The link kind.
    pub kind: EdgeKind,
}

/// A node list and an edge list. Edges whose ends are not in `nodes` are ignored.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct GraphData {
    /// The nodes, in a stable order that results keep.
    pub nodes: Vec<Node>,
    /// The edges.
    pub edges: Vec<Edge>,
}

/// Which way to follow edges (REQ-GRPH-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// Edges that point at a node.
    Incoming,
    /// Edges that start at a node.
    Outgoing,
    /// Either.
    Both,
}

/// The global graph's filters (REQ-GRPH-1). Applied in this order, so the result is well defined:
/// kinds, then text, then path, then tags, then edges, then orphans `[A]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Filter {
    /// Keep nodes whose label contains this text, ignoring case. Empty keeps all.
    pub text: String,
    /// Keep notes and attachments whose id starts with this folder prefix. `None` keeps all. Tag and
    /// ghost nodes are not affected.
    pub path_prefix: Option<String>,
    /// Keep notes that have at least one of these tags. Empty keeps all. Other kinds are not affected.
    pub tags: Vec<String>,
    /// Show attachment nodes.
    pub show_attachments: bool,
    /// Show tag nodes.
    pub show_tags: bool,
    /// Show ghost nodes for unresolved links.
    pub show_unresolved: bool,
    /// Show nodes with no edge left after filtering.
    pub show_orphans: bool,
    /// Keep only these edge kinds. `None` keeps all.
    pub edge_kinds: Option<Vec<EdgeKind>>,
}

impl Default for Filter {
    fn default() -> Self {
        Filter {
            text: String::new(),
            path_prefix: None,
            tags: Vec::new(),
            show_attachments: false,
            show_tags: false,
            show_unresolved: false,
            show_orphans: true,
            edge_kinds: None,
        }
    }
}

/// The graph model.
pub trait Graph {
    /// All nodes, in input order.
    fn nodes(&self) -> &[Node];

    /// Number of edges that connect two known nodes.
    fn edge_count(&self) -> usize;

    /// The number of edges at a node (in plus out), `None` for an unknown id (REQ-GRPH-8 shows it).
    fn degree(&self, id: &str) -> Option<usize>;

    /// The ids of the nodes one edge away, in input order, without duplicates.
    fn neighbors(&self, id: &str, direction: Direction) -> Vec<String>;

    /// The global graph under `filter` (REQ-GRPH-1). Nodes keep their input order.
    fn filtered(&self, filter: &Filter) -> GraphData;

    /// The local graph of `center` (REQ-GRPH-2): every node within `depth` edges following
    /// `direction`, and every edge between two of those nodes. Empty for an unknown center. Depth 0 is
    /// the center alone.
    fn local(&self, center: &str, depth: u32, direction: Direction) -> GraphData;
}

/// Build the model.
///
/// Not implemented yet: Gate 1 task B6.
pub fn build_graph(data: GraphData) -> Box<dyn Graph> {
    let _ = data;
    todo!("B6: graph (Gate 1, section 8.5)")
}

// ---- layout ------------------------------------------------------------------------------------

/// A position in layout units.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Point {
    /// Horizontal.
    pub x: f32,
    /// Vertical.
    pub y: f32,
}

/// Where each node is, by id.
pub type Positions = Vec<(String, Point)>;

/// Layout settings. The same graph, the same options and the same seed give the same layout, bit
/// for bit (REQ-GRPH-3).
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutOptions {
    /// Seeds the initial positions of nodes that have none.
    pub seed: u64,
    /// The distance edges pull toward. Default 30.
    pub ideal_edge_length: f32,
    /// Barnes-Hut opening angle: larger is faster and rougher. Default 0.8.
    pub theta: f32,
    /// A node moving less than this per step counts as still. Default 0.01.
    pub settle_threshold: f32,
}

impl Default for LayoutOptions {
    fn default() -> Self {
        LayoutOptions {
            seed: 1,
            ideal_edge_length: 30.0,
            theta: 0.8,
            settle_threshold: 0.01,
        }
    }
}

/// A flag another thread sets to stop a layout run (REQ-GRPH-3).
#[derive(Clone, Debug, Default)]
pub struct CancelToken(Arc<AtomicBool>);

impl CancelToken {
    /// A token that is not cancelled.
    pub fn new() -> CancelToken {
        CancelToken(Arc::new(AtomicBool::new(false)))
    }

    /// Ask the run to stop.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    /// Whether `cancel` was called.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// What one step did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StepReport {
    /// The largest distance any node moved.
    pub max_move: f32,
    /// Nothing moved more than the threshold: the layout is settled.
    pub settled: bool,
}

/// What a run did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunReport {
    /// Steps taken.
    pub steps: u32,
    /// It ended settled.
    pub settled: bool,
    /// It ended because the token was cancelled.
    pub cancelled: bool,
}

/// A force-directed layout (REQ-GRPH-3, REQ-GRPH-4). Repulsion uses a spatial approximation, so a
/// step costs about n log n; a settled layout does no work at all.
pub trait Layout {
    /// Every node's position now, in the graph's node order.
    fn positions(&self) -> Positions;

    /// One simulation step. On a settled layout it does nothing and reports `settled` with
    /// `max_move` 0, so a caller that stops redrawing on `settled` uses no CPU (INV-PERF).
    fn step(&mut self) -> StepReport;

    /// Step until settled, cancelled or `max_steps`. The token is checked before every step.
    fn run(&mut self, cancel: &CancelToken, max_steps: u32) -> RunReport;

    /// Whether the layout is settled.
    fn is_settled(&self) -> bool;

    /// Replace the graph (REQ-GRPH-4). Nodes that stay keep their positions; new nodes start next to
    /// a neighbour that has a position (or at a seeded point if none); removed nodes go. The layout
    /// is no longer settled if anything changed.
    fn update(&mut self, data: &GraphData);

    /// Drag a node to `to` and hold it there (REQ-GRPH-6). A pinned node does not move in steps.
    fn pin(&mut self, id: &str, to: Point);

    /// Let a pinned node move again.
    fn unpin(&mut self, id: &str);

    /// The node whose centre is nearest to `at` within `radius`, `None` if there is none (hit
    /// testing for hover and click). Ties go to the earlier node.
    fn hit_test(&self, at: Point, radius: f32) -> Option<String>;
}

/// Start a layout. `previous` supplies starting positions, by id, such as a cached layout
/// (REQ-GRPH-7): those nodes start there, so the first frame needs no simulation.
///
/// Not implemented yet: Gate 1 task B6.
pub fn new_layout(
    data: &GraphData,
    previous: Option<&Positions>,
    options: &LayoutOptions,
) -> Box<dyn Layout> {
    let _ = (data, previous, options);
    todo!("B6: graph (Gate 1, section 8.5)")
}

/// Write positions as text for the disposable cache under `.regolith/cache/` (REQ-GRPH-7), one node
/// per line. Reading it back gives the same numbers exactly.
///
/// Not implemented yet: Gate 1 task B6.
pub fn positions_to_text(positions: &Positions) -> String {
    let _ = positions;
    todo!("B6: graph (Gate 1, section 8.5)")
}

/// Read positions written by [`positions_to_text`]. Damaged lines are skipped: a cache is only ever
/// a hint.
///
/// Not implemented yet: Gate 1 task B6.
pub fn positions_from_text(text: &str) -> Positions {
    let _ = text;
    todo!("B6: graph (Gate 1, section 8.5)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filter_by_default_shows_notes_and_orphans_only() {
        let f = Filter::default();
        assert!(f.show_orphans && !f.show_attachments && !f.show_tags && !f.show_unresolved);
    }

    #[test]
    fn a_cancel_token_is_shared_between_clones() {
        let a = CancelToken::new();
        let b = a.clone();
        assert!(!b.is_cancelled());
        a.cancel();
        assert!(b.is_cancelled());
    }

    #[test]
    fn layout_defaults_are_the_documented_ones() {
        let o = LayoutOptions::default();
        assert_eq!((o.ideal_edge_length, o.theta), (30.0, 0.8));
    }
}
