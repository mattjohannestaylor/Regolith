//! The large-graph default (REQ-GRPH-7): above a node count the default view hides ghost, attachment and tag
//! nodes, and says so. Written from the requirement; the threshold is `[A]` until the settings say otherwise.

use crate::contract::Filter;

/// The node count above which the default view hides ghost, attachment and tag nodes (REQ-GRPH-7). `[A]`.
pub const LARGE_GRAPH_NODES: usize = 10_000;

/// What the view says when the large-graph default applied (REQ-GRPH-7, "says so").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LargeGraphNotice {
    /// How many nodes the graph has before filtering.
    pub nodes: usize,
    /// The count above which the default applies.
    pub threshold: usize,
    /// The kinds that were on in the filter and are now off: some of "ghost", "attachment", "tag".
    pub hidden: Vec<&'static str>,
}

/// Applies the large-graph default to `filter` for a graph of `nodes` nodes.
///
/// At or below `threshold` the filter is returned unchanged and there is no notice. Above it, ghost,
/// attachment and tag nodes are turned off, and the notice lists the kinds that were on before. The notice
/// is given whenever the default applies, even when nothing needed hiding, so the view can say why it is
/// limited.
pub fn apply_large_graph_default(
    filter: &Filter,
    nodes: usize,
    threshold: usize,
) -> (Filter, Option<LargeGraphNotice>) {
    if nodes <= threshold {
        return (filter.clone(), None);
    }
    let mut out = filter.clone();
    let mut hidden = Vec::new();
    if out.show_unresolved {
        out.show_unresolved = false;
        hidden.push("ghost");
    }
    if out.show_attachments {
        out.show_attachments = false;
        hidden.push("attachment");
    }
    if out.show_tags {
        out.show_tags = false;
        hidden.push("tag");
    }
    (
        out,
        Some(LargeGraphNotice {
            nodes,
            threshold,
            hidden,
        }),
    )
}
