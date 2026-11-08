//! Decorations: marks, concealment, line styles and widgets, derived from the syntax tree, the
//! selections, the mode and the overlays alone (INV-ED-5). The reveal rules are those of 5.5.

use regolith_markdown_syntax::{Attrs, ByteRange, Node, NodeKind, SyntaxSnapshot};
use regolith_markdown_text_buffer::{Selection, TextSource};

use crate::contract::{
    Decoration, DecorationKind, DecorationSource, EditorMode, LineStyle, MarkStyle, OverlayKind,
    WidgetKind,
};

const PRIORITY_MARK: i32 = 0;
const PRIORITY_LINE: i32 = 5;
const PRIORITY_CONCEAL: i32 = 10;
const PRIORITY_WIDGET: i32 = 20;
const PRIORITY_FOLD: i32 = 50;
const PRIORITY_OVERLAY: i32 = 100;

/// Everything the decorations depend on.
pub(crate) struct Inputs<'a> {
    pub text: &'a dyn TextSource,
    pub syntax: &'a dyn SyntaxSnapshot,
    /// The selections that decide what is revealed (frozen during composition).
    pub reveal: &'a [Selection],
    pub mode: EditorMode,
    pub overlays: &'a [(OverlayKind, Vec<ByteRange>)],
    pub folds: &'a [ByteRange],
}

fn conceal(range: ByteRange, substitution: Option<String>) -> Decoration {
    Decoration {
        range,
        kind: DecorationKind::Conceal { substitution },
        priority: PRIORITY_CONCEAL,
        source: DecorationSource::Syntax,
    }
}

fn widget(range: ByteRange, kind: DecorationKind) -> Decoration {
    Decoration {
        range,
        kind,
        priority: PRIORITY_WIDGET,
        source: DecorationSource::Syntax,
    }
}

fn mark(range: ByteRange, style: MarkStyle) -> Decoration {
    Decoration {
        range,
        kind: DecorationKind::Mark(style),
        priority: PRIORITY_MARK,
        source: DecorationSource::Syntax,
    }
}

fn line_style(range: ByteRange, style: LineStyle) -> Decoration {
    Decoration {
        range,
        kind: DecorationKind::LineStyle(style),
        priority: PRIORITY_LINE,
        source: DecorationSource::Syntax,
    }
}

fn is_image_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    ["png", "jpg", "jpeg", "gif", "webp", "avif", "bmp", "svg"]
        .iter()
        .any(|e| lower.ends_with(&format!(".{e}")))
}

fn depth_of(syntax: &dyn SyntaxSnapshot, node: &Node, kinds: &[NodeKind]) -> u8 {
    let mut depth = 0u8;
    let mut cur = node.parent;
    while let Some(id) = cur {
        let n = syntax.node(id);
        if kinds.contains(&n.kind) {
            depth = depth.saturating_add(1);
        }
        cur = n.parent;
    }
    depth
}

/// Compute every decoration, sorted for a stable order.
pub(crate) fn compute(inp: &Inputs<'_>) -> Vec<Decoration> {
    compute_in(inp, None)
}

/// Compute the decorations that can touch `view`, sorted for a stable order (REQ-ED-14). With `None`, every
/// decoration is computed. With a view, only the syntax nodes that overlap it are visited, and folds and overlays
/// are kept when they overlap it. Every decoration this returns for the view is the same one `compute` would give.
pub(crate) fn compute_in(inp: &Inputs<'_>, view: Option<ByteRange>) -> Vec<Decoration> {
    let in_view = |r: &ByteRange| {
        view.as_ref()
            .is_none_or(|v| r.start < v.end && v.start < r.end)
    };
    let mut out: Vec<Decoration> = Vec::new();
    let len = inp.text.len_bytes();
    let reading = inp.mode == EditorMode::Reading;
    let source = inp.mode == EditorMode::Source;
    let reveal: &[Selection] = if reading { &[] } else { inp.reveal };
    let endpoints: Vec<usize> = reveal.iter().flat_map(|s| [s.anchor, s.head]).collect();
    let touches = |range: &ByteRange| {
        endpoints
            .iter()
            .any(|&e| e >= range.start && e <= range.end)
    };
    let line_of = |offset: usize| inp.text.line_of_offset(offset.min(len));
    let on_line = |offset: usize| {
        let l = line_of(offset);
        endpoints.iter().any(|&e| line_of(e) == l)
    };

    let ids: Vec<regolith_markdown_syntax::NodeId> = match &view {
        Some(v) => inp.syntax.nodes_in(v.clone()),
        None => (0..inp.syntax.node_count())
            .map(|i| regolith_markdown_syntax::NodeId(i as u32))
            .collect(),
    };
    for id in ids {
        let node = inp.syntax.node(id);
        if node.range.start > node.range.end || node.range.end > len {
            continue;
        }
        let r = node.range.clone();
        match node.kind {
            NodeKind::Strong => out.push(mark(
                node.content_range.clone(),
                MarkStyle {
                    bold: true,
                    ..MarkStyle::default()
                },
            )),
            NodeKind::Emphasis => out.push(mark(
                node.content_range.clone(),
                MarkStyle {
                    italic: true,
                    ..MarkStyle::default()
                },
            )),
            NodeKind::Strikethrough => out.push(mark(
                node.content_range.clone(),
                MarkStyle {
                    strikethrough: true,
                    ..MarkStyle::default()
                },
            )),
            NodeKind::Highlight => out.push(mark(
                node.content_range.clone(),
                MarkStyle {
                    highlight: true,
                    ..MarkStyle::default()
                },
            )),
            NodeKind::InlineCode => out.push(mark(
                node.content_range.clone(),
                MarkStyle {
                    code: true,
                    ..MarkStyle::default()
                },
            )),
            NodeKind::Link | NodeKind::Autolink | NodeKind::Wikilink => out.push(mark(
                node.content_range.clone(),
                MarkStyle {
                    underline: true,
                    ..MarkStyle::default()
                },
            )),
            NodeKind::Heading => {
                let level = match node.attrs {
                    Attrs::Heading { level, .. } => level,
                    _ => 1,
                };
                out.push(line_style(r.clone(), LineStyle::Heading(level)));
            }
            NodeKind::BlockQuote => {
                let depth =
                    depth_of(inp.syntax, node, &[NodeKind::BlockQuote, NodeKind::Callout]) + 1;
                out.push(line_style(r.clone(), LineStyle::Quote(depth)));
            }
            NodeKind::Callout => {
                let kind = match &node.attrs {
                    Attrs::Callout { callout_type, .. } => {
                        inp.text.slice(callout_type.clone()).to_lowercase()
                    }
                    _ => String::new(),
                };
                out.push(line_style(r.clone(), LineStyle::Callout(kind)));
            }
            NodeKind::ListItem => {
                let depth = depth_of(inp.syntax, node, &[NodeKind::ListItem]);
                out.push(line_style(r.clone(), LineStyle::ListIndent(depth)));
            }
            _ => {}
        }
        if source {
            continue;
        }

        match node.kind {
            // Inline elements with markers: concealed unless an endpoint is inside or touching.
            NodeKind::Emphasis
            | NodeKind::Strong
            | NodeKind::Strikethrough
            | NodeKind::Highlight
            | NodeKind::InlineCode
            | NodeKind::Link
            | NodeKind::InlineFootnote => {
                if !touches(&r) {
                    for m in node.open_markers.iter().chain(&node.close_markers) {
                        if m.start < m.end {
                            out.push(conceal(m.clone(), None));
                        }
                    }
                }
            }
            NodeKind::Wikilink => {
                if !touches(&r) {
                    for m in node.open_markers.iter().chain(&node.close_markers) {
                        if m.start < m.end {
                            out.push(conceal(m.clone(), None));
                        }
                    }
                    if let Attrs::Wikilink(w) = &node.attrs {
                        if let Some(alias) = &w.alias {
                            if node.content_range.start < alias.start {
                                out.push(conceal(node.content_range.start..alias.start, None));
                            }
                        }
                    }
                }
            }
            NodeKind::Embed | NodeKind::Image => {
                if !touches(&r) {
                    let name = match &node.attrs {
                        Attrs::Embed(w) => inp.text.slice(w.target.clone()).into_owned(),
                        Attrs::Image {
                            destination: Some(d),
                            ..
                        } => inp.text.slice(d.clone()).into_owned(),
                        _ => String::new(),
                    };
                    let image = node.kind == NodeKind::Image || is_image_name(&name);
                    let alone = node.parent.is_some_and(|p| {
                        let parent = inp.syntax.node(p);
                        parent.kind == NodeKind::Paragraph && parent.range == r
                    });
                    let kind = if image {
                        WidgetKind::Image
                    } else {
                        WidgetKind::Embed
                    };
                    if alone {
                        out.push(widget(r.clone(), DecorationKind::BlockWidget(kind)));
                    } else {
                        out.push(widget(r.clone(), DecorationKind::InlineWidget(kind)));
                    }
                }
            }
            NodeKind::InlineMath => {
                if !touches(&r) {
                    out.push(widget(
                        r.clone(),
                        DecorationKind::InlineWidget(WidgetKind::Math),
                    ));
                }
            }
            NodeKind::FootnoteReference => {
                if !touches(&r) {
                    out.push(widget(
                        r.clone(),
                        DecorationKind::InlineWidget(WidgetKind::Footnote),
                    ));
                }
            }
            // Block markers: concealed unless an endpoint is on the marker's line.
            NodeKind::Heading => {
                if matches!(node.attrs, Attrs::Heading { setext: false, .. }) {
                    for m in node.open_markers.iter().chain(&node.close_markers) {
                        if m.start < m.end && !on_line(m.start) {
                            out.push(conceal(m.clone(), None));
                        }
                    }
                }
            }
            NodeKind::BlockQuote | NodeKind::Callout => {
                for m in &node.open_markers {
                    if m.start < m.end && !on_line(m.start) {
                        out.push(conceal(m.clone(), None));
                    }
                }
            }
            NodeKind::ListItem => {
                if let Some(sub) = &node.substitution {
                    if !on_line(sub.marker.start) {
                        let has_task = node
                            .children
                            .iter()
                            .any(|&c| inp.syntax.node(c).kind == NodeKind::TaskCheckbox);
                        out.push(conceal(
                            sub.marker.clone(),
                            if has_task {
                                None
                            } else {
                                Some(sub.text.clone())
                            },
                        ));
                    }
                }
            }
            NodeKind::TaskCheckbox => {
                if !on_line(r.start) {
                    let checked = matches!(
                        node.attrs,
                        Attrs::TaskCheckbox { status } if status == 'x' || status == 'X'
                    );
                    out.push(widget(
                        r.clone(),
                        DecorationKind::InlineWidget(WidgetKind::Checkbox { checked }),
                    ));
                }
            }
            // Block widgets: output while no endpoint is in them, source when one enters.
            NodeKind::Table => {
                if !touches(&r) {
                    out.push(widget(
                        r.clone(),
                        DecorationKind::BlockWidget(WidgetKind::Table),
                    ));
                }
            }
            NodeKind::TocMarker => {
                // A `[TOC]` line alone in its paragraph is drawn as a table of contents while no
                // endpoint is in it; the text itself is never changed (REQ-TOC-2).
                if !touches(&r) {
                    out.push(widget(
                        r.clone(),
                        DecorationKind::BlockWidget(WidgetKind::Toc),
                    ));
                }
            }
            NodeKind::MathBlock => {
                if !touches(&r) {
                    out.push(widget(
                        r.clone(),
                        DecorationKind::BlockWidget(WidgetKind::Math),
                    ));
                }
            }
            NodeKind::Frontmatter => {
                if !touches(&r) {
                    out.push(widget(
                        r.clone(),
                        DecorationKind::BlockWidget(WidgetKind::Properties),
                    ));
                }
            }
            NodeKind::CodeBlock => {
                if let Attrs::CodeBlock {
                    language: Some(lang),
                    ..
                } = &node.attrs
                {
                    // The registry decides what is a block (REQ-BLK-1); this is the reveal rule R3
                    // (REQ-BLK-2): the drawn block while no selection endpoint is inside the fence.
                    let word = inp.text.slice(lang.clone());
                    if !touches(&r) {
                        match regolith_markdown_syntax::block_kind(&word) {
                            Some("mermaid") => out.push(widget(
                                r.clone(),
                                DecorationKind::BlockWidget(WidgetKind::Mermaid),
                            )),
                            Some(kind) => out.push(widget(
                                r.clone(),
                                DecorationKind::BlockWidget(WidgetKind::Block(kind)),
                            )),
                            None => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }

    for fold in inp.folds {
        if fold.start < fold.end && fold.end <= len && in_view(fold) {
            out.push(Decoration {
                range: fold.clone(),
                kind: DecorationKind::Fold,
                priority: PRIORITY_FOLD,
                source: DecorationSource::Syntax,
            });
        }
    }
    for (kind, ranges) in inp.overlays {
        for range in ranges {
            if range.start <= range.end && range.end <= len && in_view(range) {
                out.push(Decoration {
                    range: range.clone(),
                    kind: if *kind == OverlayKind::GitDiff {
                        DecorationKind::Gutter
                    } else {
                        DecorationKind::Mark(MarkStyle::default())
                    },
                    priority: PRIORITY_OVERLAY,
                    source: DecorationSource::Overlay(*kind),
                });
            }
        }
    }
    out.sort_by(|a, b| {
        a.range
            .start
            .cmp(&b.range.start)
            .then(b.range.end.cmp(&a.range.end))
            .then(a.priority.cmp(&b.priority))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use regolith_markdown_syntax::{ParseOptions, parse};
    use regolith_markdown_text_buffer::open;

    fn concealed(text: &str, caret: usize) -> Vec<ByteRange> {
        let buffer = open(text.as_bytes()).expect("utf-8");
        let service = parse(text, &ParseOptions::default());
        let snapshot = service.snapshot();
        let reveal = [Selection::caret(caret)];
        let inputs = Inputs {
            text: buffer.as_source(),
            syntax: snapshot.as_ref(),
            reveal: &reveal,
            mode: EditorMode::LivePreview,
            overlays: &[],
            folds: &[],
        };
        let mut v = crate::contract::concealed_ranges(&compute(&inputs));
        v.sort_by_key(|r| r.start);
        v
    }

    #[test]
    fn bold_markers_follow_the_caret() {
        assert_eq!(concealed("a **bold** b", 0), vec![2..4, 8..10]);
        assert!(concealed("a **bold** b", 6).is_empty());
        assert!(concealed("a **bold** b", 2).is_empty());
        assert_eq!(concealed("a **bold** b", 11), vec![2..4, 8..10]);
    }

    #[test]
    fn heading_markers_follow_the_line() {
        assert!(concealed("# Title\nbody", 3).is_empty());
        assert_eq!(concealed("# Title\nbody", 10), vec![0..2]);
    }
}
