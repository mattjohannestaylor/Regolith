//! The syntax tree as built by the parser, flattened into the arena the contract exposes, and the
//! snapshot and service types on top of it.

use std::collections::HashSet;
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
    let (root, _, _) = crate::blocks::parse_document(text, options);
    let mut out = Vec::new();
    flatten_into(root, None, &mut out);
    out
}

#[derive(Clone)]
pub(crate) struct Snapshot {
    version: Version,
    nodes: Vec<Node>,
    /// The document's link reference definitions (normalized labels).
    defs: HashSet<String>,
    /// The byte ranges of the lines that hold those definitions.
    def_lines: Vec<ByteRange>,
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
        let contains = |n: &Node| {
            if empty {
                n.range.start <= range.start && range.start < n.range.end
            } else {
                n.range.start < range.end && range.start < n.range.end
            }
        };
        // Nodes are in pre-order, so their starts never decrease. Everything whose start is at or
        // after `range.start` begins at one partition point; anything that starts earlier and still
        // reaches into the range contains `range.start`, so it is an ancestor of that point.
        let first = self.nodes.partition_point(|n| n.range.start < range.start);
        let mut out: Vec<NodeId> = Vec::new();
        if first > 0 {
            let mut cur = Some(self.nodes[first - 1].id);
            while let Some(id) = cur {
                let node = &self.nodes[id.0 as usize];
                if contains(node) {
                    out.push(id);
                }
                cur = node.parent;
            }
            out.reverse();
        }
        for node in self.nodes.iter().skip(first) {
            let past = if empty {
                node.range.start > range.start
            } else {
                node.range.start >= range.end
            };
            if past {
                break;
            }
            if contains(node) {
                out.push(node.id);
            }
        }
        out
    }
}

fn build_snapshot(text: &str, options: &ParseOptions, version: Version) -> Snapshot {
    let (root, defs, def_lines) = crate::blocks::parse_document(text, options);
    let mut nodes = Vec::new();
    flatten_into(root, None, &mut nodes);
    Snapshot {
        version,
        nodes,
        defs,
        def_lines,
    }
}

/// A node's depth below the document: the document is 0, a top-level block is 1.
fn depth_of(nodes: &[Node], mut id: NodeId) -> usize {
    let mut depth = 0;
    while let Some(parent) = nodes[id.0 as usize].parent {
        id = parent;
        depth += 1;
    }
    depth
}

fn shift_range(range: &mut ByteRange, delta: isize) {
    range.start = (range.start as isize + delta).max(0) as usize;
    range.end = (range.end as isize + delta).max(0) as usize;
}

fn shift_attrs(attrs: &mut Attrs, delta: isize) {
    let opt = |r: &mut Option<ByteRange>, delta: isize| {
        if let Some(r) = r {
            shift_range(r, delta);
        }
    };
    match attrs {
        Attrs::None
        | Attrs::Heading { .. }
        | Attrs::ListItem { .. }
        | Attrs::TaskCheckbox { .. } => {}
        Attrs::Link {
            destination,
            title,
            reference,
        } => {
            opt(destination, delta);
            opt(title, delta);
            opt(reference, delta);
        }
        Attrs::Image { alt, destination } => {
            shift_range(alt, delta);
            opt(destination, delta);
        }
        Attrs::Callout {
            callout_type,
            title,
            ..
        } => {
            shift_range(callout_type, delta);
            opt(title, delta);
        }
        Attrs::CodeBlock { language, .. } => opt(language, delta),
        Attrs::Table(table) => {
            for row in &mut table.cells {
                for cell in row {
                    shift_range(cell, delta);
                }
            }
        }
        Attrs::Wikilink(target) | Attrs::Embed(target) => {
            shift_range(&mut target.target, delta);
            opt(&mut target.fragment, delta);
            opt(&mut target.alias, delta);
        }
        Attrs::Tag { name } => shift_range(name, delta),
        Attrs::BlockId { id } => shift_range(id, delta),
        Attrs::Footnote { label } => shift_range(label, delta),
    }
}

/// Move every byte range a node owns, including the ones in its attributes and substitution.
fn shift(node: &mut Node, delta: isize) {
    shift_range(&mut node.range, delta);
    shift_range(&mut node.content_range, delta);
    for r in node.open_markers.iter_mut().chain(&mut node.close_markers) {
        shift_range(r, delta);
    }
    shift_attrs(&mut node.attrs, delta);
    if let Some(sub) = &mut node.substitution {
        shift_range(&mut sub.marker, delta);
    }
}

struct Service {
    options: ParseOptions,
    snapshot: Arc<Snapshot>,
}

impl Service {
    /// Update the tree for a single edit by re-parsing only the top-level blocks around it and
    /// shifting the nodes after them (REQ-ED-14: a keystroke in a large note must not re-parse the
    /// note). `None` means the edit can change the structure beyond the re-parsed span — the caller
    /// then re-parses the whole document. `text` is the whole new text.
    fn incremental(&mut self, text: &dyn TextSource, applied: &Applied) -> Option<ByteRange> {
        let len = text.len_bytes();
        if applied.deltas.len() != 1 || self.snapshot.version != applied.old_version {
            return None;
        }
        let delta_info = &applied.deltas[0];
        let old_len = self.snapshot.nodes.first()?.range.end;
        let removed = delta_info.range.end.checked_sub(delta_info.range.start)?;
        let delta = delta_info.new_len as isize - removed as isize;
        if (old_len as isize + delta) != len as isize || delta_info.range.start > old_len {
            return None;
        }
        // A definition line anywhere changes how reference links parse in every block.
        for r in &self.snapshot.def_lines {
            if r.start < delta_info.range.end && delta_info.range.start < r.end {
                return None;
            }
        }
        let kids = self.snapshot.nodes.first()?.children.clone();
        if kids.is_empty() {
            return None;
        }
        // The block holding the edit, with one neighbour on each side: an edit can merge or split
        // blocks at either boundary. A block's range leaves out the spaces that end its last line, so the edit is
        // looked up by the start of its line.
        let edited_line = text
            .line_range(text.line_of_offset(delta_info.range.start))
            .start;
        let i = kids
            .iter()
            .position(|&c| self.snapshot.nodes[c.0 as usize].range.end >= edited_line)
            .unwrap_or(kids.len() - 1);
        let first = i.saturating_sub(1);
        let last = (i + 1).min(kids.len() - 1);
        let span_start = self.snapshot.nodes[kids[first].0 as usize].range.start;
        let span_end = self.snapshot.nodes[kids[last].0 as usize].range.end;
        // Whole lines, so the parse starts and ends on block boundaries.
        let start = text
            .line_range_with_break(text.line_of_offset(span_start.min(delta_info.range.start)))
            .start;
        let end_old = span_end.max(delta_info.range.end);
        let end = text
            .line_range_with_break(text.line_of_offset((end_old as isize + delta).max(0) as usize))
            .end;
        if start > end || end > len {
            return None;
        }
        // The first node after the span, in the old tree.
        let cut = match kids.get(last + 1) {
            Some(&next) => next.0 as usize,
            None => self.snapshot.nodes.len(),
        };
        let first_id = kids[first].0 as usize;

        let region = text.slice(start..end);
        // A line that now ends in `$$` or `%%` can close a block opened anywhere above, and `---` or `...` the
        // frontmatter. Plain characters typed into
        // a line cannot make one, so typing inside a formula stays cheap.
        let from = delta_info.range.start - start;
        let to = (from + delta_info.new_len).min(region.len());
        if removed > 0 || region[from..to].contains(['$', '%', '-', '.', '\n']) {
            let first = region[..from].rfind('\n').map_or(0, |i| i + 1);
            let last = region[to..].find('\n').map_or(region.len(), |i| to + i);
            let starts_with_rule = text.slice(text.line_range(0)).trim_end() == "---";
            let closes = |line: &str| {
                let line = line.trim_end();
                line.ends_with("$$")
                    || line.ends_with("%%")
                    || (starts_with_rule && (line == "---" || line == "..."))
            };
            if region[first..last].lines().any(closes) {
                return None;
            }
        }
        // A new definition line inside the span would change the document's definitions.
        // An edited fence line can also change them: definitions are only the lines block
        // parse recognises, so opening or closing a fence reclassifies the
        // definition-looking lines after it — bail when a recorded definition sits at or
        // after the edit (the span scan above covers definition-looking lines inside the
        // span, including ones a removed fence used to hide).
        let edit_range = delta_info.range.start..delta_info.range.start + delta_info.new_len;
        let mut fence_changed = false;
        let mut offset = start;
        for line in region.split_inclusive('\n') {
            let body = line.trim_end_matches(['\n', '\r']);
            if crate::blocks::link_ref_label(body).is_some() {
                return None;
            }
            let t = body.trim_start();
            if (t.starts_with("```") || t.starts_with("~~~"))
                && offset < edit_range.end
                && edit_range.start < offset + line.len()
            {
                fence_changed = true;
            }
            offset += line.len();
        }
        if fence_changed
            && self
                .snapshot
                .def_lines
                .iter()
                .any(|r| r.start >= delta_info.range.start)
        {
            return None;
        }
        let (root, unclosed) =
            crate::blocks::parse_region(&region, &self.options, &self.snapshot.defs, start == 0);
        // `$$`, `%%`, `<!--` or a fence without its partner in here can pair with one after the span and take in
        // the blocks between.
        if unclosed && end < len {
            return None;
        }
        let mut region_nodes = Vec::new();
        flatten_into(root, None, &mut region_nodes);
        let new_nodes = &region_nodes[1..];
        // The last block must be the one that was there, moved as a whole. Otherwise lines after the span could
        // belong to it now, and only the whole note shows where it ends.
        if last + 1 < kids.len() {
            let old = &self.snapshot.nodes[kids[last].0 as usize];
            let new = new_nodes
                .iter()
                .rev()
                .find(|node| node.parent == Some(NodeId(0)))?;
            let moved = |at: usize| at as isize + delta - start as isize;
            if delta_info.range.end > old.range.start
                || old.kind != new.kind
                || moved(old.range.start) != new.range.start as isize
                || moved(old.range.end) != new.range.end as isize
            {
                return None;
            }
        }

        // Shape equality: the same pre-order sequence of kinds and depths means the same tree with
        // the same node ids, so the new ranges can replace the old ones in place.
        if new_nodes.len() != cut - first_id {
            return None;
        }
        for (offset, new) in new_nodes.iter().enumerate() {
            let old = &self.snapshot.nodes[first_id + offset];
            if old.kind != new.kind
                || old.open_markers.len() != new.open_markers.len()
                || old.close_markers.len() != new.close_markers.len()
                || std::mem::discriminant(&old.attrs) != std::mem::discriminant(&new.attrs)
                || std::mem::discriminant(&old.substitution)
                    != std::mem::discriminant(&new.substitution)
                || depth_of(&self.snapshot.nodes, NodeId((first_id + offset) as u32))
                    != depth_of(&region_nodes, NodeId((offset + 1) as u32))
            {
                return None;
            }
        }

        let snapshot = Arc::make_mut(&mut self.snapshot);
        snapshot.version = applied.new_version;
        for (offset, new) in new_nodes.iter().enumerate() {
            let mut shifted = new.clone();
            shift(&mut shifted, start as isize);
            let old = &mut snapshot.nodes[first_id + offset];
            old.range = shifted.range;
            old.content_range = shifted.content_range;
            old.open_markers = shifted.open_markers;
            old.close_markers = shifted.close_markers;
            old.substitution = shifted.substitution;
            old.attrs = shifted.attrs;
        }
        for node in &mut snapshot.nodes[cut..] {
            shift(node, delta);
        }
        snapshot.nodes[0].range = 0..len;
        snapshot.nodes[0].content_range = 0..len;
        for r in &mut snapshot.def_lines {
            if r.start >= end_old {
                r.start = (r.start as isize + delta).max(0) as usize;
                r.end = (r.end as isize + delta).max(0) as usize;
            }
        }
        Some(start..len)
    }
}

impl SyntaxService for Service {
    fn apply(&mut self, text: &dyn TextSource, applied: &Applied) -> SyntaxChange {
        // The incremental path reads only the edited span; the full text is copied only when the
        // whole document has to be parsed again.
        let dirty = match self.incremental(text, applied) {
            Some(dirty) => dirty,
            None => {
                let full = text.text();
                self.snapshot = Arc::new(build_snapshot(&full, &self.options, applied.new_version));
                0..full.len()
            }
        };
        SyntaxChange {
            dirty_range: dirty,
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
