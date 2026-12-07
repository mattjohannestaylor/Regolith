//! ED-5 (D259): the HTML block keeps the space at a run boundary.

use regolith_markdown_render_diagrams::{
    DrawOp, HtmlDocument, HtmlElement, HtmlNode, HtmlRenderer, OwnLayout, Theme,
};

fn el(tag: &str, children: Vec<HtmlNode>) -> HtmlNode {
    HtmlNode::Element(HtmlElement {
        tag: tag.into(),
        attrs: Vec::new(),
        style: String::new(),
        children,
    })
}

fn text(s: &str) -> HtmlNode {
    HtmlNode::Text(s.into())
}

#[test]
fn req_blocks_html_1_run_boundary_keeps_spaces() {
    let doc = HtmlDocument {
        nodes: vec![el(
            "p",
            vec![
                text("A safe "),
                el("b", vec![text("HTML")]),
                text(" block with a "),
                el("u", vec![text("link")]),
            ],
        )],
    };
    let theme = Theme {
        id: "dark".into(),
        foreground: "#e9edf1".into(),
        background: "#070203".into(),
    };
    let layout = OwnLayout.layout(&doc, 600.0, &theme);
    let joined: String = layout
        .ops
        .iter()
        .filter_map(|op| match op {
            DrawOp::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(joined, "A safe HTML block with a link");
    // The underlined word carries no space of its own, so the underline starts at the word.
    let link = layout.ops.iter().find_map(|op| match op {
        DrawOp::Text {
            text,
            underline: true,
            ..
        } => Some(text.clone()),
        _ => None,
    });
    assert_eq!(link.as_deref(), Some("link"));
    // The SVG names the bundled face and keeps the spaces.
    let svg = layout.svg();
    assert!(svg.contains("font-family=\"CommitMono\""), "{svg}");
    assert!(svg.contains("xml:space=\"preserve\""), "{svg}");
    assert!(!svg.contains("Inter"), "{svg}");
}
