//! The outline model (REQ-TOC-1): headings as a collapsible tree, the current section, and the jump
//! target of a click. Pure: the panel and the `[TOC]` widget both draw these rows.

use std::collections::BTreeSet;

use regolith_markdown_app_model::{Value, parse_settings};
use regolith_markdown_syntax::HeadingRef;

/// The highest heading level shown by default: every level, so the outline is unfiltered.
pub const DEFAULT_OUTLINE_MAX_LEVEL: u8 = 6;

/// The settings key that stores the chosen maximum outline heading level (1 to 6).
pub const OUTLINE_MAX_LEVEL_KEY: &str = "outline.max_level";

/// Keep a maximum heading level inside the six heading levels.
pub fn clamp_outline_level(level: u8) -> u8 {
    level.clamp(1, DEFAULT_OUTLINE_MAX_LEVEL)
}

/// The maximum heading level stored in a settings file's text, or 6 when it is absent or
/// damaged. Kept pure beside the outline model so the settings round trip is testable headless.
pub fn outline_max_level_in(text: &str) -> u8 {
    match parse_settings(text)
        .ok()
        .and_then(|doc| doc.get(OUTLINE_MAX_LEVEL_KEY))
    {
        Some(Value::Int(level)) => level.clamp(1, i64::from(DEFAULT_OUTLINE_MAX_LEVEL)) as u8,
        _ => DEFAULT_OUTLINE_MAX_LEVEL,
    }
}

/// A settings file's text with the maximum outline heading level set, keeping every other key,
/// comment and layout (SET-5). Pure: the caller writes the returned text.
pub fn settings_with_outline_max_level(existing: &str, level: u8) -> Result<String, String> {
    let mut doc = parse_settings(existing).map_err(|e| e.to_string())?;
    doc.set(
        OUTLINE_MAX_LEVEL_KEY,
        Value::Int(i64::from(clamp_outline_level(level))),
    );
    Ok(doc.to_toml())
}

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

/// The node at `path` from the top, or `None` if the path leaves the tree.
fn node_at<'a>(nodes: &'a [OutlineNode], path: &[usize]) -> Option<&'a OutlineNode> {
    let mut at = nodes;
    let mut node = None;
    for &i in path {
        let next = at.get(i)?;
        node = Some(next);
        at = &next.children;
    }
    node
}

/// How many headings the note has, at every level.
pub fn heading_count(outline: &Outline) -> usize {
    fn count(nodes: &[OutlineNode]) -> usize {
        nodes.iter().map(|n| 1 + count(&n.children)).sum()
    }
    count(&outline.nodes)
}

/// The rows to draw, hiding the children of collapsed nodes. When the current section is inside a
/// collapsed node, that node is the one marked.
pub fn outline_rows(
    outline: &Outline,
    collapsed: &BTreeSet<Vec<usize>>,
    caret: usize,
) -> Vec<OutlineRow> {
    outline_rows_up_to(
        outline,
        collapsed,
        caret,
        DEFAULT_OUTLINE_MAX_LEVEL,
    )
}

/// The rows to draw when the panel shows headings at levels 1 through `max_level` only. A deeper
/// heading is left out; a visible heading is still foldable only over its visible children, and
/// the current section under a hidden heading is marked on its deepest visible parent. Visible
/// rows keep their tree paths, so folding, jumps and the context menu act on the same node.
pub fn outline_rows_up_to(
    outline: &Outline,
    collapsed: &BTreeSet<Vec<usize>>,
    caret: usize,
    max_level: u8,
) -> Vec<OutlineRow> {
    let max_level = clamp_outline_level(max_level);
    let current = current_section(outline, caret);
    // Cut the current path to its deepest visible node, then at the first collapsed ancestor.
    let marked: Option<Vec<usize>> = current.and_then(|path| {
        let mut visible = 0;
        for depth in 1..=path.len() {
            match node_at(&outline.nodes, &path[..depth]) {
                Some(node) if node.level <= max_level => visible = depth,
                _ => break,
            }
        }
        if visible == 0 {
            return None;
        }
        let path = &path[..visible];
        for k in 0..path.len() {
            if k + 1 < path.len() && collapsed.contains(&path[..=k]) {
                return Some(path[..=k].to_vec());
            }
        }
        Some(path.to_vec())
    });
    fn walk(
        nodes: &[OutlineNode],
        prefix: &mut Vec<usize>,
        collapsed: &BTreeSet<Vec<usize>>,
        max_level: u8,
        marked: &Option<Vec<usize>>,
        out: &mut Vec<OutlineRow>,
    ) {
        for (i, n) in nodes.iter().enumerate() {
            // Children are always deeper than their parent, so a hidden node hides its whole
            // subtree as well.
            if n.level > max_level {
                continue;
            }
            prefix.push(i);
            let has_children = n.children.iter().any(|c| c.level <= max_level);
            let is_collapsed = has_children && collapsed.contains(prefix.as_slice());
            out.push(OutlineRow {
                path: prefix.clone(),
                depth: prefix.len() - 1,
                level: n.level,
                text: n.text.clone(),
                jump_to: n.offset,
                has_children,
                collapsed: is_collapsed,
                current: marked.as_deref() == Some(prefix.as_slice()),
            });
            if !is_collapsed {
                walk(
                    &n.children,
                    prefix,
                    collapsed,
                    max_level,
                    marked,
                    out,
                );
            }
            prefix.pop();
        }
    }
    let mut out = Vec::new();
    walk(
        &outline.nodes,
        &mut Vec::new(),
        collapsed,
        max_level,
        &marked,
        &mut out,
    );
    out
}
