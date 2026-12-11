//! The outline model (REQ-TOC-1): headings as a collapsible tree, the current section, and the jump
//! target of a click. Pure: the panel and the `[TOC]` widget both draw these rows.

use std::collections::BTreeSet;

use regolith_markdown_syntax::HeadingRef;

/// One heading and what sits under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineNode {
    /// Level 1 to 6.
    pub level: u8,
    /// Rendered heading text for display (Md 2): `HeadingRef::plain`, inline markup
    /// dropped. Identity comparisons use the raw source text, never this string.
    pub text: String,
    /// Where the heading line starts: the jump target.
    pub offset: usize,
    /// Where its section ends: the start of the next heading of the same or a higher level, or the
    /// end of the note.
    pub end: usize,
    /// Deeper headings in this section.
    pub children: Vec<OutlineNode>,
}

/// The tree of a note's headings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outline {
    /// Top-level nodes.
    pub nodes: Vec<OutlineNode>,
    /// Length of the note in bytes.
    pub len: usize,
}

/// One visible row of the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineRow {
    /// Index path from the top: `[1, 0]` is the first child of the second heading.
    pub path: Vec<usize>,
    /// Nesting depth, 0 at the top.
    pub depth: usize,
    /// Heading level.
    pub level: u8,
    /// Heading text.
    pub text: String,
    /// The offset a click jumps to.
    pub jump_to: usize,
    /// Whether the heading has children.
    pub has_children: bool,
    /// Whether its children are hidden.
    pub collapsed: bool,
    /// Whether the caret is in this section (the deepest visible one is marked).
    pub current: bool,
}

struct Flat {
    level: u8,
    text: String,
    offset: usize,
    end: usize,
}

fn nest(flat: &[Flat], i: &mut usize, parent_level: u8) -> Vec<OutlineNode> {
    let mut out = Vec::new();
    while *i < flat.len() && flat[*i].level > parent_level {
        let f = &flat[*i];
        *i += 1;
        let children = nest(flat, i, f.level);
        out.push(OutlineNode {
            level: f.level,
            text: f.text.clone(),
            offset: f.offset,
            end: f.end,
            children,
        });
    }
    out
}

/// Build the tree from a note's headings (`scan(text).headings`) and its length. A skipped level
/// (a `###` right under a `#`) nests as a child.
pub fn build_outline(headings: &[HeadingRef], text_len: usize) -> Outline {
    let mut flat: Vec<Flat> = Vec::with_capacity(headings.len());
    for (i, h) in headings.iter().enumerate() {
        let end = headings[i + 1..]
            .iter()
            .find(|n| n.level <= h.level)
            .map_or(text_len, |n| n.range.start);
        flat.push(Flat {
            level: h.level,
            text: h.plain.clone(),
            offset: h.range.start,
            end,
        });
    }
    let mut at = 0;
    Outline {
        nodes: nest(&flat, &mut at, 0),
        len: text_len,
    }
}

/// The path of the deepest section holding `caret`, or `None` before the first heading.
pub fn current_section(outline: &Outline, caret: usize) -> Option<Vec<usize>> {
    fn walk(nodes: &[OutlineNode], caret: usize, len: usize) -> Option<Vec<usize>> {
        for (i, n) in nodes.iter().enumerate() {
            if n.offset <= caret && (caret < n.end || n.end == len) {
                let mut path = vec![i];
                if let Some(rest) = walk(&n.children, caret, len) {
                    path.extend(rest);
                }
                return Some(path);
            }
        }
        None
    }
    walk(&outline.nodes, caret, outline.len)
}

/// Collapse or expand the node at `path`.
pub fn toggle_collapsed(collapsed: &mut BTreeSet<Vec<usize>>, path: &[usize]) {
    if !collapsed.remove(path) {
        collapsed.insert(path.to_vec());
    }
}

/// The rows to draw, hiding the children of collapsed nodes. When the current section is inside a
/// collapsed node, that node is the one marked.
pub fn outline_rows(
    outline: &Outline,
    collapsed: &BTreeSet<Vec<usize>>,
    caret: usize,
) -> Vec<OutlineRow> {
    let current = current_section(outline, caret);
    // Cut the current path at the first collapsed ancestor.
    let marked: Option<Vec<usize>> = current.map(|path| {
        for k in 0..path.len() {
            if k + 1 < path.len() && collapsed.contains(&path[..=k]) {
                return path[..=k].to_vec();
            }
        }
        path
    });
    fn walk(
        nodes: &[OutlineNode],
        prefix: &mut Vec<usize>,
        collapsed: &BTreeSet<Vec<usize>>,
        marked: &Option<Vec<usize>>,
        out: &mut Vec<OutlineRow>,
    ) {
        for (i, n) in nodes.iter().enumerate() {
            prefix.push(i);
            let is_collapsed = !n.children.is_empty() && collapsed.contains(prefix.as_slice());
            out.push(OutlineRow {
                path: prefix.clone(),
                depth: prefix.len() - 1,
                level: n.level,
                text: n.text.clone(),
                jump_to: n.offset,
                has_children: !n.children.is_empty(),
                collapsed: is_collapsed,
                current: marked.as_deref() == Some(prefix.as_slice()),
            });
            if !is_collapsed {
                walk(&n.children, prefix, collapsed, marked, out);
            }
            prefix.pop();
        }
    }
    let mut out = Vec::new();
    walk(
        &outline.nodes,
        &mut Vec::new(),
        collapsed,
        &marked,
        &mut out,
    );
    out
}
