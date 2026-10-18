//! The syntax tree as built by the parser, flattened into the arena the contract exposes, and the
//! snapshot and service types on top of it.

use std::sync::Arc;

use regolith_markdown_text_buffer::{Applied, TextSource, Version};

use crate::contract::{
    Attrs, ByteRange, Node, NodeId, NodeKind, ParseOptions, Substitution, SyntaxChange,
    SyntaxService, SyntaxSnapshot,
};

/// A node while the tree is being built. Children are nested, ids are assigned on flattening.
pub(crate) struct TNode {
    pub kind: NodeKind,
    pub range: ByteRange,
    pub content: ByteRange,
    pub open: Vec<ByteRange>,
    pub close: Vec<ByteRange>,
    pub subst: Option<Substitution>,
    pub attrs: Attrs,
    pub children: Vec<TNode>,
}

impl TNode {
    /// A node with no markers whose content is its whole range.
    pub(crate) fn new(kind: NodeKind, range: ByteRange) -> TNode {
        TNode {
            kind,
            content: range.clone(),
            range,
            open: Vec::new(),
            close: Vec::new(),
            subst: None,
            attrs: Attrs::None,
            children: Vec::new(),
        }
    }
}

fn flatten_into(t: TNode, parent: Option<NodeId>, out: &mut Vec<Node>) -> NodeId {
    let id = NodeId(out.len() as u32);
    out.push(Node {
        id,
        kind: t.kind,
        range: t.range,
        content_range: t.content,
        open_markers: t.open,
        close_markers: t.close,
        substitution: t.subst,
        attrs: t.attrs,
        parent,
        children: Vec::new(),
    });
    let mut kids = Vec::with_capacity(t.children.len());
    for child in t.children {
        kids.push(flatten_into(child, Some(id), out));
    }
    out[id.0 as usize].children = kids;
    id
}

/// Parse `text` and return the nodes in document order (ids are positions).
pub(crate) fn build_nodes(text: &str, options: &ParseOptions) -> Vec<Node> {
    let root = crate::blocks::parse_document(text, options);
    let mut out = Vec::new();
    flatten_into(root, None, &mut out);
    out
}

pub(crate) struct Snapshot {
    version: Version,
    nodes: Vec<Node>,
}

impl SyntaxSnapshot for Snapshot {
    fn version(&self) -> Version {
        self.version
    }

    fn root(&self) -> NodeId {
        NodeId(0)
    }

    fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.0 as usize]
    }

    fn node_count(&self) -> usize {
        self.nodes.len()
    }

    fn deepest_node_at(&self, offset: usize) -> NodeId {
        let mut current = NodeId(0);
        loop {
            let node = &self.nodes[current.0 as usize];
            let next = node.children.iter().copied().find(|c| {
                let r = &self.nodes[c.0 as usize].range;
                r.start <= offset && offset < r.end
            });
            match next {
                Some(c) => current = c,
                None => return current,
            }
        }
    }

    fn nodes_in(&self, range: ByteRange) -> Vec<NodeId> {
        let empty = range.start >= range.end;
        self.nodes
            .iter()
            .filter(|n| {
                if empty {
                    n.range.start <= range.start && range.start < n.range.end
                } else {
                    n.range.start < range.end && range.start < n.range.end
                }
            })
            .map(|n| n.id)
            .collect()
    }
}

fn build_snapshot(text: &str, options: &ParseOptions, version: Version) -> Snapshot {
    Snapshot {
        version,
        nodes: build_nodes(text, options),
    }
}

struct Service {
    options: ParseOptions,
    snapshot: Arc<Snapshot>,
}

impl SyntaxService for Service {
    fn apply(&mut self, text: &dyn TextSource, applied: &Applied) -> SyntaxChange {
        let full = text.text();
        let len = full.len();
        self.snapshot = Arc::new(build_snapshot(&full, &self.options, applied.new_version));
        SyntaxChange {
            dirty_range: 0..len,
            version: applied.new_version,
        }
    }

    fn snapshot(&self) -> Arc<dyn SyntaxSnapshot> {
        let shared: Arc<dyn SyntaxSnapshot> = self.snapshot.clone();
        shared
    }
}

pub(crate) fn new_service(text: &str, options: &ParseOptions) -> Box<dyn SyntaxService> {
    Box::new(Service {
        options: *options,
        snapshot: Arc::new(build_snapshot(text, options, Version(0))),
    })
}
