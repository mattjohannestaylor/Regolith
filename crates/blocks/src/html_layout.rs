//! The bridge from the sanitizer's tree to the layout of `render-diagrams` (6.18.4, D67).
//!
//! The sanitizer's [`SanitizedHtml`] is the only thing the layout sees (INV-BLK-2): the source text
//! is dropped before layout. [`document_of`] copies the tree into the plain types of
//! `render-diagrams`, which keeps that crate free of this one, and [`layout_html`] runs the
//! default backend, [`OwnLayout`](regolith_markdown_render_diagrams::OwnLayout) (D67, DEFAULTED).
//!
//! Nothing here runs code, opens the network or reads a file (P12).

use regolith_markdown_render_diagrams::{
    HtmlDocument, HtmlElement, HtmlLayout, HtmlNode, HtmlRenderer, OwnLayout, Theme,
};

use crate::sanitize::{HtmlNode as SanNode, SanitizedHtml};

fn convert(nodes: &[SanNode]) -> Vec<HtmlNode> {
    nodes
        .iter()
        .map(|n| match n {
            SanNode::Text(t) => HtmlNode::Text(t.clone()),
            SanNode::Element(e) => HtmlNode::Element(HtmlElement {
                tag: e.tag.to_string(),
                attrs: e
                    .attrs
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.clone()))
                    .collect(),
                style: e.style.clone(),
                children: convert(&e.children),
            }),
        })
        .collect()
}

/// The tree of a sanitized block in the layout's own types.
pub fn document_of(out: &SanitizedHtml) -> HtmlDocument {
    HtmlDocument {
        nodes: convert(&out.nodes),
    }
}

/// Lay out a sanitized block at `width` with the default backend (D67, DEFAULTED to own layout).
pub fn layout_html(out: &SanitizedHtml, width: f32, theme: &Theme) -> HtmlLayout {
    OwnLayout.layout(&document_of(out), width, theme)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sanitize::sanitize_html;

    #[test]
    fn the_sanitized_tree_lays_out_and_hostile_parts_never_reach_it() {
        let theme = Theme {
            id: "light".into(),
            foreground: "#000000".into(),
            background: "#ffffff".into(),
        };
        let out =
            sanitize_html("<p>Hi <script>alert(1)</script><b>there</b></p>").expect("sanitize");
        let doc = document_of(&out);
        let svg = layout_html(&out, 400.0, &theme).svg();
        assert!(svg.contains("Hi") && svg.contains("there"));
        assert!(
            !svg.contains("alert"),
            "script content is removed before layout"
        );
        assert_eq!(doc.nodes.len(), out.nodes.len());
    }
}
