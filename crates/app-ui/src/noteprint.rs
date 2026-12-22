//! A note as it is read, for paper (D360, REQ-CMD-6): the syntax tree becomes the layout engine's
//! elements, so headings, lists, tables, code and drawings print as such and frontmatter, comments
//! and markers do not. The note itself is only read (P2).

use regolith_markdown_blocks::layout_html;
use regolith_markdown_blocks::sanitize::sanitize_html;
use std::cell::RefCell;

use regolith_markdown_pdf_core::PdfOp;
use regolith_markdown_render_diagrams::html::{
    BASE_SIZE, HtmlDocument, HtmlElement, HtmlNode, placed,
};
use regolith_markdown_render_diagrams::{DrawOp, HtmlLayout, HtmlRenderer, OwnLayout, Theme};
use regolith_markdown_syntax::{
    Alignment, Attrs, Node, NodeId, NodeKind, ParseOptions, SyntaxSnapshot, parse,
};

use crate::print::PrintKind;
use crate::printing::{BODY_SIZE, PrintInput, html_ops, input_of_block, map_op};

/// Draws the block of a fence, `None` when `kind` is not drawn.
pub type Draw<'a> = &'a dyn Fn(&str, &str, f32) -> Option<regolith_markdown_blocks::BlockOutput>;

/// A typeset formula. All sizes are in em, from its top left.
#[derive(Clone, Debug, PartialEq)]
pub struct Formula {
    /// Width.
    pub width: f32,
    /// Height.
    pub height: f32,
    /// From the top to the baseline; a formula on its own line has none.
    pub baseline: Option<f32>,
    /// The operations.
    pub ops: Vec<PdfOp>,
}

/// Typesets LaTeX, on its own line when the second argument is true. `None` when it cannot: it then prints as LaTeX.
pub type Typeset<'a> = &'a dyn Fn(&str, bool) -> Option<Formula>;

struct Page<'a> {
    text: &'a str,
    tree: &'a dyn SyntaxSnapshot,
    theme: Theme,
    /// The width in layout units.
    width: f32,
    draw: Draw<'a>,
    typeset: Typeset<'a>,
    /// The formulas in lines of text so far; the layout knows them by their place here.
    formulas: RefCell<Vec<Formula>>,
}

/// What `text` prints as on a page `width` points wide.
pub fn note_inputs(
    text: &str,
    width: f32,
    draw: Draw<'_>,
    typeset: Typeset<'_>,
) -> Vec<PrintInput> {
    let tree = parse(text, &ParseOptions::default()).snapshot();
    let page = Page {
        text,
        tree: tree.as_ref(),
        theme: Theme {
            id: "print".into(),
            foreground: "#1a1a1a".into(),
            background: "#ffffff".into(),
        },
        width: width / SCALE,
        draw,
        typeset,
        formulas: RefCell::default(),
    };
    let mut out = Vec::new();
    for node in page.children(tree.root()) {
        page.block(node, &mut out);
    }
    out
}

/// Points per layout unit.
const SCALE: f32 = BODY_SIZE / BASE_SIZE;

fn element(tag: &str, children: Vec<HtmlNode>) -> HtmlNode {
    with_attr(tag, None, "", children)
}

fn with_attr(
    tag: &str,
    attr: Option<(&str, String)>,
    style: &str,
    children: Vec<HtmlNode>,
) -> HtmlNode {
    HtmlNode::Element(HtmlElement {
        tag: tag.to_string(),
        attrs: attr
            .into_iter()
            .map(|(name, value)| (name.to_string(), value))
            .collect(),
        style: style.to_string(),
        children,
    })
}

fn words(text: impl Into<String>) -> HtmlNode {
    HtmlNode::Text(text.into())
}

impl<'a> Page<'a> {
    fn children(&self, id: NodeId) -> impl Iterator<Item = &'a Node> {
        let tree = self.tree;
        tree.node(id)
            .children
            .iter()
            .map(move |child| tree.node(*child))
    }

    fn slice(&self, range: &std::ops::Range<usize>) -> &'a str {
        self.text.get(range.clone()).unwrap_or_default()
    }

    /// Lay out one top-level block.
    fn block(&self, node: &Node, out: &mut Vec<PrintInput>) {
        let kind = match node.kind {
            NodeKind::Heading => PrintKind::Heading,
            NodeKind::CodeBlock => {
                if let Some(drawn) = self.drawing(node) {
                    out.push(drawn);
                    return;
                }
                PrintKind::Code
            }
            NodeKind::MathBlock => {
                let latex = self.slice(&node.content_range).trim();
                if let Some(formula) = (self.typeset)(latex, true) {
                    // In the middle of the page, as in the note.
                    let wide = formula.width * BODY_SIZE;
                    let left = ((self.width * SCALE - wide) / 2.0).max(0.0);
                    let to_place = |x: f32, y: f32| (left + x * BODY_SIZE, y * BODY_SIZE);
                    out.push(PrintInput::Drawing {
                        width: wide + 2.0 * left,
                        height: formula.height * BODY_SIZE,
                        ops: formula
                            .ops
                            .iter()
                            .map(|op| map_op(op, to_place, BODY_SIZE))
                            .collect(),
                        unsupported: 0,
                    });
                    return;
                }
                PrintKind::Code
            }
            NodeKind::HtmlBlock => {
                if let Ok(html) = sanitize_html(self.slice(&node.range)) {
                    let layout = layout_html(&html, self.width, &self.theme);
                    out.push(rows(&layout, PrintKind::Paragraph, &[]));
                }
                return;
            }
            NodeKind::List => PrintKind::ListItem,
            _ => PrintKind::Paragraph,
        };
        let doc = HtmlDocument {
            nodes: self.html(node),
        };
        if !doc.nodes.is_empty() {
            let layout = OwnLayout.layout(&doc, self.width, &self.theme);
            out.push(rows(&layout, kind, &self.formulas.borrow()));
        }
    }

    /// The room for a formula in a line, in a list or in a table.
    fn formula(&self, latex: &str, block: bool) -> Option<HtmlNode> {
        /// The height of the middle of a formula over the baseline, in em.
        const AXIS: f32 = 0.25;
        let formula = (self.typeset)(latex, block)?;
        let up = formula.baseline.unwrap_or(formula.height / 2.0 + AXIS);
        let down = (formula.height - up).max(0.0);
        let mut formulas = self.formulas.borrow_mut();
        let node = placed(formulas.len(), formula.width, up, down);
        formulas.push(Formula {
            baseline: Some(up),
            ..formula
        });
        Some(node)
    }

    fn drawing(&self, node: &Node) -> Option<PrintInput> {
        let Attrs::CodeBlock {
            language: Some(language),
            ..
        } = &node.attrs
        else {
            return None;
        };
        let output = (self.draw)(
            self.slice(language),
            self.slice(&node.content_range),
            self.width,
        )?;
        match input_of_block(&output, self.width, &self.theme)? {
            PrintInput::Drawing {
                width,
                height,
                ops,
                unsupported,
            } => Some(PrintInput::Drawing {
                width: width * SCALE,
                height: height * SCALE,
                ops: ops
                    .iter()
                    .map(|op| crate::printing::scaled(op, SCALE))
                    .collect(),
                unsupported,
            }),
            other => Some(other),
        }
    }

    fn blocks(&self, node: &Node) -> Vec<HtmlNode> {
        self.children(node.id)
            .flat_map(|child| self.html(child))
            .collect()
    }

    /// A block as elements; nothing for what is not shown.
    fn html(&self, node: &Node) -> Vec<HtmlNode> {
        match node.kind {
            NodeKind::Frontmatter
            | NodeKind::LinkReferenceDefinition
            | NodeKind::Comment
            | NodeKind::BlockId => Vec::new(),
            NodeKind::Heading => {
                let level = match node.attrs {
                    Attrs::Heading { level, .. } => level,
                    _ => 1,
                };
                vec![element(&format!("h{level}"), self.inline(node))]
            }
            NodeKind::ThematicBreak => vec![element("hr", Vec::new())],
            NodeKind::BlockQuote => vec![element("blockquote", self.blocks(node))],
            NodeKind::Callout => {
                let mut children = Vec::new();
                if let Attrs::Callout {
                    callout_type,
                    title,
                    ..
                } = &node.attrs
                {
                    let name = self.slice(title.as_ref().unwrap_or(callout_type)).trim();
                    let mut letters = name.chars();
                    let name: String = letters
                        .next()
                        .map(|first| first.to_uppercase().chain(letters).collect())
                        .unwrap_or_default();
                    children.push(element("p", vec![element("b", vec![words(name)])]));
                }
                children.extend(self.blocks(node));
                vec![element("blockquote", children)]
            }
            NodeKind::List => vec![self.list(node)],
            NodeKind::CodeBlock => vec![element("pre", vec![words(self.code(node))])],
            NodeKind::MathBlock => {
                let latex = self.slice(&node.content_range).trim();
                match self.formula(latex, true) {
                    Some(formula) => vec![element("p", vec![formula])],
                    None => vec![element("pre", vec![words(latex)])],
                }
            }
            NodeKind::HtmlBlock => vec![element("p", vec![words(self.slice(&node.range))])],
            NodeKind::Table => vec![self.table(node)],
            NodeKind::FootnoteDefinition => {
                let mut children = Vec::new();
                if let Attrs::Footnote { label } = &node.attrs {
                    children.push(words(format!("[{}] ", self.slice(label))));
                }
                let blocks: Vec<&Node> = self.children(node.id).collect();
                match blocks.split_first() {
                    Some((first, rest)) if first.kind == NodeKind::Paragraph => {
                        children.extend(self.inline(first));
                        let mut out = vec![element("p", children)];
                        out.extend(rest.iter().flat_map(|block| self.html(block)));
                        out
                    }
                    _ => {
                        children.extend(self.inline(node));
                        vec![element("p", children)]
                    }
                }
            }
            NodeKind::TocMarker => {
                let headings = self
                    .children(self.tree.root())
                    .filter(|n| n.kind == NodeKind::Heading)
                    .map(|heading| element("li", self.inline(heading)))
                    .collect();
                vec![element("ul", headings)]
            }
            NodeKind::Document => self.blocks(node),
            _ => {
                let inline = self.inline(node);
                if inline.is_empty() {
                    Vec::new()
                } else {
                    vec![element("p", inline)]
                }
            }
        }
    }

    fn list(&self, node: &Node) -> HtmlNode {
        let mut start = None;
        let items: Vec<HtmlNode> = self
            .children(node.id)
            .map(|item| {
                if let Attrs::ListItem {
                    ordered: true,
                    number,
                } = item.attrs
                {
                    start = start.or(number.or(Some(1)));
                }
                let mut children = Vec::new();
                for child in self.children(item.id) {
                    match child.kind {
                        NodeKind::TaskCheckbox => {
                            let done = !matches!(child.attrs, Attrs::TaskCheckbox { status: ' ' });
                            children.push(words(if done { "[x] " } else { "[ ] " }));
                        }
                        // The words of an item stand beside its bullet, without a paragraph's gap.
                        NodeKind::Paragraph => children.extend(self.inline(child)),
                        _ => children.extend(self.html(child)),
                    }
                }
                element("li", children)
            })
            .collect();
        match start {
            Some(number) => with_attr("ol", Some(("start", number.to_string())), "", items),
            None => element("ul", items),
        }
    }

    fn table(&self, node: &Node) -> HtmlNode {
        let alignments = match &node.attrs {
            Attrs::Table(table) => table.alignments.clone(),
            _ => Vec::new(),
        };
        let rows = self
            .children(node.id)
            .filter(|row| row.kind == NodeKind::TableRow)
            .enumerate()
            .map(|(r, row)| {
                let cells = self
                    .children(row.id)
                    .enumerate()
                    .map(|(c, cell)| {
                        let style = match alignments.get(c) {
                            Some(Alignment::Center) => "text-align: center",
                            Some(Alignment::Right) => "text-align: right",
                            _ => "",
                        };
                        let tag = if r == 0 { "th" } else { "td" };
                        with_attr(tag, None, style, self.inline(cell))
                    })
                    .collect();
                element("tr", cells)
            })
            .collect();
        element("table", rows)
    }

    fn code(&self, node: &Node) -> String {
        let code = self.slice(&node.content_range);
        let fenced = matches!(node.attrs, Attrs::CodeBlock { fenced: true, .. });
        let lines: Vec<&str> = code
            .trim_end()
            .lines()
            .map(|line| match line.strip_prefix("    ") {
                Some(rest) if !fenced => rest,
                _ => line,
            })
            .collect();
        lines.join("\n").replace('\t', "    ")
    }

    /// The words of a node with their styles.
    fn inline(&self, node: &Node) -> Vec<HtmlNode> {
        let mut out = Vec::new();
        let mut at = node.content_range.start;
        for child in self.children(node.id) {
            if child.range.start >= at {
                self.plain(at..child.range.start, &mut out);
                self.span(child, &mut out);
                at = child.range.end;
            }
        }
        self.plain(at..node.content_range.end.max(at), &mut out);
        out
    }

    /// Text without styles: a line break in the note is one on paper, without the marks that a
    /// quote or a list puts at the start of the next line.
    fn plain(&self, range: std::ops::Range<usize>, out: &mut Vec<HtmlNode>) {
        for (i, line) in self.slice(&range).split('\n').enumerate() {
            let mut line = line;
            if i > 0 {
                out.push(element("br", Vec::new()));
                line = line.trim_start_matches([' ', '\t', '>']);
            }
            if !line.is_empty() {
                out.push(words(line));
            }
        }
    }

    fn span(&self, node: &Node, out: &mut Vec<HtmlNode>) {
        let styled = |tag: &str| element(tag, self.inline(node));
        match node.kind {
            NodeKind::Text => self.plain(node.range.clone(), out),
            NodeKind::Emphasis => out.push(styled("em")),
            NodeKind::Strong => out.push(styled("strong")),
            NodeKind::Strikethrough => out.push(styled("s")),
            NodeKind::Highlight => out.push(styled("mark")),
            NodeKind::Link => out.push(styled("a")),
            NodeKind::InlineCode | NodeKind::InlineMath => {
                let code = self.slice(&node.content_range).trim();
                let formula = (node.kind == NodeKind::InlineMath)
                    .then(|| self.formula(code, false))
                    .flatten();
                out.push(formula.unwrap_or_else(|| element("code", vec![words(code)])));
            }
            NodeKind::Autolink => {
                let link = self.slice(&node.range).trim_matches(['<', '>']);
                out.push(element("a", vec![words(link)]));
            }
            NodeKind::Image => {
                let (alt, destination) = match &node.attrs {
                    Attrs::Image { alt, destination } => (
                        self.slice(alt),
                        destination.as_ref().map(|d| self.slice(d)).unwrap_or(""),
                    ),
                    _ => ("", ""),
                };
                let name = if alt.trim().is_empty() {
                    destination
                } else {
                    alt
                };
                out.push(picture(name));
            }
            NodeKind::Wikilink | NodeKind::Embed => {
                let (target, alias) = match &node.attrs {
                    Attrs::Wikilink(to) | Attrs::Embed(to) => {
                        let target = self.slice(&to.target).trim();
                        let name = match &to.fragment {
                            Some(part) if target.is_empty() => self.slice(part).trim().to_string(),
                            Some(part) => format!("{target} > {}", self.slice(part).trim()),
                            None => target.to_string(),
                        };
                        (name, to.alias.as_ref().map(|a| self.slice(a).trim()))
                    }
                    _ => (self.slice(&node.content_range).to_string(), None),
                };
                if node.kind == NodeKind::Embed {
                    out.push(picture(&target));
                } else {
                    let shown = alias.filter(|a| !a.is_empty()).unwrap_or(&target);
                    out.push(element("a", vec![words(shown)]));
                }
            }
            NodeKind::FootnoteReference => {
                let label = match &node.attrs {
                    Attrs::Footnote { label } => self.slice(label),
                    _ => self.slice(&node.content_range),
                };
                out.push(element("sup", vec![words(format!("[{label}]"))]));
            }
            NodeKind::InlineFootnote => {
                out.push(words(" ("));
                out.extend(self.inline(node));
                out.push(words(")"));
            }
            NodeKind::Comment | NodeKind::BlockId => {}
            NodeKind::InlineHtml => {
                if self.slice(&node.range).to_lowercase().starts_with("<br") {
                    out.push(element("br", Vec::new()));
                }
            }
            NodeKind::HardBreak => out.push(element("br", Vec::new())),
            NodeKind::Escape => out.push(words(
                self.slice(&node.range).strip_prefix('\\').unwrap_or("\\"),
            )),
            NodeKind::Entity => out.push(words(entity(self.slice(&node.range)))),
            _ => self.plain(node.range.clone(), out),
        }
    }
}

/// The PDF writer draws text and paths only, so a picture is named where it stands.
fn picture(name: &str) -> HtmlNode {
    element("em", vec![words(format!("[{}]", name.trim()))])
}

fn entity(text: &str) -> String {
    let name = text.trim_start_matches('&').trim_end_matches(';');
    let number = name.strip_prefix('#').and_then(|n| {
        match n.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => n.parse().ok(),
        }
        .and_then(char::from_u32)
    });
    let named = match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        "copy" => Some('©'),
        "hellip" => Some('…'),
        "ndash" => Some('–'),
        "mdash" => Some('—'),
        _ => None,
    };
    number
        .or(named)
        .map_or_else(|| text.to_string(), String::from)
}

/// Cut a layout into rows a page may end after: never through a line of text. Backgrounds and
/// table lines are cut with the rows.
fn rows(layout: &HtmlLayout, kind: PrintKind, formulas: &[Formula]) -> PrintInput {
    let mut spans: Vec<(f32, f32)> = layout
        .ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Text { y, size, .. } => Some((y - size, y + size * 0.35)),
            DrawOp::Placed { y, up, down, .. } => Some((y - up, y + down)),
            _ => None,
        })
        .collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Lines that share some height, such as the cells of a table row, are one row.
    let mut merged: Vec<(f32, f32)> = Vec::new();
    for (top, bottom) in spans {
        match merged.last_mut() {
            Some(last) if top < last.1 => last.1 = last.1.max(bottom),
            _ => merged.push((top, bottom)),
        }
    }
    let mut cuts = vec![0.0];
    cuts.extend(merged.windows(2).map(|pair| (pair[0].1 + pair[1].0) / 2.0));
    cuts.push(layout.height.max(merged.last().map_or(0.0, |last| last.1)));
    let mut parts: Vec<Vec<DrawOp>> = vec![Vec::new(); cuts.len() - 1];
    for op in &layout.ops {
        let (top, bottom) = match op {
            DrawOp::Text { y, .. } | DrawOp::Placed { y, .. } => (*y, *y),
            DrawOp::Rect { y, h, .. } => (*y, y + h),
            DrawOp::Line { y1, y2, .. } => (y1.min(*y2), y1.max(*y2)),
        };
        let first = cuts[1..cuts.len() - 1].partition_point(|cut| *cut <= top);
        for (i, part) in parts.iter_mut().enumerate().skip(first) {
            let (from, to) = (cuts[i], cuts[i + 1]);
            if i > first && from >= bottom {
                break;
            }
            part.push(cut_op(op, from, to));
        }
    }
    let rows = parts
        .into_iter()
        .zip(cuts.windows(2))
        .map(|(ops, cut)| {
            let layout = HtmlLayout {
                width: layout.width,
                height: cut[1] - cut[0],
                ops,
                truncated: false,
            };
            let mut ops = html_ops(&layout);
            for op in &layout.ops {
                let DrawOp::Placed { id, x, y, size, .. } = op else {
                    continue;
                };
                let Some(formula) = formulas.get(*id) else {
                    continue;
                };
                let top = y - formula.baseline.unwrap_or(formula.height) * size;
                let to_place = |a: f32, b: f32| (x + a * size, top + b * size);
                ops.extend(formula.ops.iter().map(|op| map_op(op, to_place, *size)));
            }
            let ops = ops
                .iter()
                .map(|op| crate::printing::scaled(op, SCALE))
                .collect();
            (layout.height * SCALE, ops)
        })
        .collect();
    PrintInput::Rows {
        kind,
        rows,
        truncated: layout.truncated,
    }
}

/// The part of `op` between `from` and `to`, measured from `from`.
fn cut_op(op: &DrawOp, from: f32, to: f32) -> DrawOp {
    let inside = |v: f32| v.clamp(from, to) - from;
    let mut op = op.clone();
    match &mut op {
        DrawOp::Text { y, .. } | DrawOp::Placed { y, .. } => *y -= from,
        DrawOp::Rect { y, h, .. } => {
            let bottom = inside(*y + *h);
            *y = inside(*y);
            *h = bottom - *y;
        }
        DrawOp::Line { y1, y2, .. } => {
            *y1 = inside(*y1);
            *y2 = inside(*y2);
        }
    }
    op
}

#[cfg(test)]
mod tests {
    use regolith_markdown_pdf_core::{MinimalPdfWriter, PdfFont, PdfOp};

    use super::*;
    use crate::printing::{PrintOptions, print_document};

    fn pages(text: &str) -> Vec<Vec<(String, PdfFont, f32)>> {
        let options = PrintOptions::a4("t");
        let width = options.page_width - 2.0 * options.margin;
        let items = note_inputs(text, width, &|_, _, _| None, &|_, _| None);
        let printed = print_document(&items, &options, &MinimalPdfWriter).expect("printed");
        for page in &printed.pages {
            for op in &page.ops {
                if let PdfOp::Text { y, .. } = op {
                    assert!(*y > options.margin && *y < options.page_height - options.margin);
                }
            }
        }
        printed
            .pages
            .iter()
            .map(|page| {
                page.ops
                    .iter()
                    .filter_map(|op| match op {
                        PdfOp::Text {
                            text, font, size, ..
                        } => Some((text.clone(), *font, *size)),
                        _ => None,
                    })
                    .collect()
            })
            .collect()
    }

    fn printed(text: &str) -> String {
        let pages = pages(text);
        let runs: Vec<String> = pages.concat().into_iter().map(|run| run.0).collect();
        runs.join("|")
    }

    #[test]
    fn a_note_prints_as_it_reads() {
        let note = "---\ntitle: secret\n---\n# Big *one*\n\nA **bold** [link](u) and [[Note|alias]] ^id\nnext line %%hidden%%\n\n- a\n  - b\n- [x] done\n\n3. three\n4. four\n\n> [!note] Mind\n> this\n\n> quoted\n> twice\n\n| H | I |\n|---|--:|\n| 1 | `2` |\n\n```rust\nfn a() {\n    b();\n}\n```\n\n---\n\nx[^1] &amp; \\* ![pic](a.png) ![[b.png]]\n\n[^1]: the note\n";
        let text = printed(note);
        for hidden in [
            "secret", "**", "](", "[[", "^id", "hidden", "> ", "|--", "```", "rust", "&amp;", "\\",
        ] {
            assert!(!text.contains(hidden), "{hidden:?} in {text}");
        }
        for shown in [
            "Big",
            "bold",
            "link",
            "alias",
            "next line",
            "[x] done",
            "3.",
            "4.",
            "Mind",
            "this",
            "quoted",
            "twice",
            "    b();",
            "[1]",
            "& *",
            "[pic]",
            "[b.png]",
            "the note",
        ] {
            assert!(text.contains(shown), "no {shown:?} in {text}");
        }
        let runs = pages(note).concat();
        let of = |word: &str| runs.iter().find(|run| run.0.contains(word)).expect(word);
        assert_eq!(of("Big").1, PdfFont::HelveticaBold);
        assert_eq!(of("bold").1, PdfFont::HelveticaBold);
        assert_eq!(of("b();").1, PdfFont::Courier);
        assert!(of("Big").2 > of("quoted").2 * 1.5);
        assert!((of("quoted").2 - BODY_SIZE).abs() < 0.01);
    }

    #[test]
    fn a_comment_of_several_paragraphs_is_never_printed() {
        let text = printed("Seen.\n%%\nsecret one\n\nsecret two\n%%\nSeen again.");
        assert!(!text.contains("secret") && !text.contains("%%"), "{text}");
        assert!(
            text.contains("Seen.") && text.contains("Seen again."),
            "{text}"
        );
    }

    #[test]
    fn long_blocks_run_over_pages_without_losing_a_line() {
        let list: String = (0..200).map(|i| format!("- item {i}\n")).collect();
        let code: String = (0..200).map(|i| format!("line {i}\n")).collect();
        let rows: String = (0..200).map(|i| format!("| row {i} | x |\n")).collect();
        let text = format!("{list}\n```\n{code}```\n\n| a | b |\n|---|---|\n{rows}");
        let pages = pages(&text);
        assert!(pages.len() > 8, "{} pages", pages.len());
        let all = printed(&text);
        for i in 0..200 {
            for name in ["item", "line", "row"] {
                let wanted = format!("{name} {i}");
                let found = all.split('|').any(|run| run.trim().ends_with(&wanted));
                assert!(found, "{wanted}");
            }
        }
    }

    /// D360 (X5): a formula prints as its picture, on the baseline of its line and in the size of the text around it;
    /// one that cannot be typeset prints as its LaTeX.
    #[test]
    fn a_formula_prints_as_its_picture() {
        use regolith_markdown_pdf_core::{PathSeg, PdfRgb};
        let typeset = |latex: &str, block: bool| {
            (latex != "bad").then(|| Formula {
                width: 2.0,
                height: 1.5,
                baseline: (!block).then_some(1.0),
                ops: vec![PdfOp::Path {
                    segs: vec![PathSeg::Move(0.0, 1.0), PathSeg::Line(2.0, 1.0)],
                    fill: None,
                    stroke: Some((PdfRgb { r: 0, g: 0, b: 0 }, 0.1)),
                }],
            })
        };
        let lines = |input: &PrintInput| -> Vec<(f32, f32, f32)> {
            let ops: Vec<PdfOp> = match input {
                PrintInput::Rows { rows, .. } => rows.iter().flat_map(|r| r.1.clone()).collect(),
                PrintInput::Drawing { ops, .. } => ops.clone(),
                PrintInput::Paragraph { .. } => Vec::new(),
            };
            ops.iter()
                .filter_map(|op| match op {
                    PdfOp::Path {
                        segs,
                        stroke: Some(_),
                        ..
                    } => match segs[..] {
                        [PathSeg::Move(x, y), PathSeg::Line(to, _)] => Some((x, y, to - x)),
                        _ => None,
                    },
                    _ => None,
                })
                .collect()
        };
        let note = "a $x$ b\n\n# $x$\n\n$$\ny\n$$\n\n- $$\n  z\n  $$\n\n$bad$\n";
        let items = note_inputs(note, 480.0, &|_, _, _| None, &typeset);
        assert_eq!(items.len(), 5, "{items:?}");
        let PrintInput::Rows { rows, .. } = &items[0] else {
            panic!("{items:?}");
        };
        let baseline = rows[0].1.iter().find_map(|op| match op {
            PdfOp::Text { y, .. } => Some(*y),
            _ => None,
        });
        let drawn = lines(&items[0]);
        assert_eq!(drawn.len(), 1);
        assert_eq!(Some(drawn[0].1), baseline, "on the baseline of the words");
        assert!((drawn[0].2 - 2.0 * BODY_SIZE).abs() < 0.01, "{drawn:?}");
        assert!(
            lines(&items[1])[0].2 > drawn[0].2 * 1.2,
            "larger in a heading"
        );
        let PrintInput::Drawing { width, height, .. } = &items[2] else {
            panic!("{items:?}");
        };
        assert!((width - 480.0).abs() < 0.01 && *height == 1.5 * BODY_SIZE);
        let block = lines(&items[2])[0];
        assert!((block.0 + block.2 / 2.0 - 240.0).abs() < 0.01, "{block:?}");
        assert_eq!(lines(&items[3]).len(), 1, "in a list too");
        assert!(lines(&items[4]).is_empty());
    }

    #[test]
    fn a_drawn_fence_prints_its_drawing() {
        let draw = |kind: &str, source: &str, width: f32| {
            crate::blockviews::draw_block(kind, source, width as u32, None)
        };
        let note = "```mermaid\ngraph TD\n  Alpha --> Beta\n```\n\n```text\nplain\n```\n";
        let items = note_inputs(note, 480.0, &draw, &|_, _| None);
        assert!(matches!(items[0], PrintInput::Drawing { .. }), "{items:?}");
        assert!(matches!(items[1], PrintInput::Rows { .. }));
    }
}
