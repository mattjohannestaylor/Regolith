//! The graph model: neighbours, filters and local graphs (REQ-GRPH-1, REQ-GRPH-2).

use std::collections::HashMap;

use crate::contract::{Direction, Edge, Filter, Graph, GraphData, Node, NodeKind};

pub(crate) struct GraphImpl {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    index: HashMap<String, usize>,
}

pub(crate) fn build(data: GraphData) -> Box<dyn Graph> {
    let index: HashMap<String, usize> = data
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id.clone(), i))
        .collect();
    let edges: Vec<Edge> = data
        .edges
        .into_iter()
        .filter(|e| index.contains_key(&e.from) && index.contains_key(&e.to))
        .collect();
    Box::new(GraphImpl {
        nodes: data.nodes,
        edges,
        index,
    })
}

impl Graph for GraphImpl {
    fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    fn edge_count(&self) -> usize {
        self.edges.len()
    }

    fn degree(&self, id: &str) -> Option<usize> {
        self.index.get(id)?;
        Some(
            self.edges
                .iter()
                .filter(|e| e.from == id || e.to == id)
                .count(),
        )
    }

    fn neighbors(&self, id: &str, direction: Direction) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for e in &self.edges {
            let other = match direction {
                Direction::Outgoing if e.from == id => Some(&e.to),
                Direction::Incoming if e.to == id => Some(&e.from),
                Direction::Both if e.from == id => Some(&e.to),
                Direction::Both if e.to == id => Some(&e.from),
                _ => None,
            };
            if let Some(o) = other
                && !out.contains(o)
            {
                out.push(o.clone());
            }
        }
        out
    }

    fn filtered(&self, filter: &Filter) -> GraphData {
        let text = filter.text.to_lowercase();
        let keep = |n: &Node| -> bool {
            let kind_ok = match n.kind {
                NodeKind::Note => true,
                NodeKind::Attachment => filter.show_attachments,
                NodeKind::Tag => filter.show_tags,
                NodeKind::Ghost => filter.show_unresolved,
            };
            if !kind_ok {
                return false;
            }
            if !text.is_empty() && !n.label.to_lowercase().contains(&text) {
                return false;
            }
            if let Some(prefix) = &filter.path_prefix
                && matches!(n.kind, NodeKind::Note | NodeKind::Attachment)
                && !n.id.starts_with(prefix.as_str())
            {
                return false;
            }
            if !filter.tags.is_empty()
                && n.kind == NodeKind::Note
                && !n.tags.iter().any(|t| filter.tags.contains(t))
            {
                return false;
            }
            true
        };
        let mut nodes: Vec<Node> = self.nodes.iter().filter(|n| keep(n)).cloned().collect();
        let kept: std::collections::HashSet<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
        let edges: Vec<Edge> = self
            .edges
            .iter()
            .filter(|e| kept.contains(e.from.as_str()) && kept.contains(e.to.as_str()))
            .filter(|e| {
                filter
                    .edge_kinds
                    .as_ref()
                    .is_none_or(|k| k.contains(&e.kind))
            })
            .cloned()
            .collect();
        if !filter.show_orphans {
            let linked: std::collections::HashSet<&str> = edges
                .iter()
                .flat_map(|e| [e.from.as_str(), e.to.as_str()])
                .collect();
            nodes.retain(|n| linked.contains(n.id.as_str()));
        }
        GraphData { nodes, edges }
    }

    fn local(&self, center: &str, depth: u32, direction: Direction) -> GraphData {
        if !self.index.contains_key(center) {
            return GraphData::default();
        }
        let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
        seen.insert(center);
        let mut frontier: Vec<&str> = vec![center];
        for _ in 0..depth {
            let mut next: Vec<&str> = Vec::new();
            for id in &frontier {
                for e in &self.edges {
                    let other = match direction {
                        Direction::Outgoing if e.from == *id => Some(e.to.as_str()),
                        Direction::Incoming if e.to == *id => Some(e.from.as_str()),
                        Direction::Both if e.from == *id => Some(e.to.as_str()),
                        Direction::Both if e.to == *id => Some(e.from.as_str()),
                        _ => None,
                    };
                    if let Some(o) = other
                        && seen.insert(o)
                    {
                        next.push(o);
                    }
                }
            }
            if next.is_empty() {
                break;
            }
            frontier = next;
        }
        GraphData {
            nodes: self
                .nodes
                .iter()
                .filter(|n| seen.contains(n.id.as_str()))
                .cloned()
                .collect(),
            edges: self
                .edges
                .iter()
                .filter(|e| seen.contains(e.from.as_str()) && seen.contains(e.to.as_str()))
                .cloned()
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::EdgeKind;

    fn node(id: &str) -> Node {
        Node {
            id: id.to_string(),
            kind: NodeKind::Note,
            label: id.to_string(),
            tags: vec![],
        }
    }

    fn edge(a: &str, b: &str) -> Edge {
        Edge {
            from: a.to_string(),
            to: b.to_string(),
            kind: EdgeKind::Wikilink,
        }
    }

    #[test]
    fn local_graphs_follow_direction_and_depth() {
        let g = build(GraphData {
            nodes: vec![node("a"), node("b"), node("c")],
            edges: vec![edge("a", "b"), edge("b", "c")],
        });
        assert_eq!(g.local("a", 1, Direction::Outgoing).nodes.len(), 2);
        assert_eq!(g.local("a", 2, Direction::Outgoing).nodes.len(), 3);
        assert_eq!(g.local("a", 2, Direction::Incoming).nodes.len(), 1);
        assert_eq!(g.local("zz", 2, Direction::Both), GraphData::default());
    }
}
