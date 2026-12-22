//! The sanitizers of `rg-html` and `rg-svg` (6.18.4, 6.18.5): an allowlist, never a blocklist.
//!
//! Both read the source with a small tolerant tokenizer ([`markup`]), keep only what the allowlist
//! names while building a tree, and write that tree in one canonical form. They never panic, do
//! linear work, and never repair a disallowed part into something else: it is removed and counted
//! in a [`SanitizeReport`] (REQ-BLK-8). `verify_output` of each module checks the output again
//! against the allowlist, independently, for the property tests of INV-BLK-2.

mod css;
mod html;
mod markup;
mod svg;
mod url;

pub use css::{StyleResult, filter_style, is_allowed_property};
pub use html::{
    HTML_ELEMENTS, HTML_REMOVED_WITH_CONTENT, HtmlElement, HtmlNode, SanitizedHtml, sanitize_html,
    serialize as serialize_html, verify_output as verify_html_output,
};
pub use svg::{
    MAX_GENERATED_SVG, SVG_ELEMENTS, SVG_NS, SVG_REMOVED_WITH_CONTENT, SanitizedSvg, SvgElement,
    SvgNode, is_allowed_attribute, sanitize_generated_svg, sanitize_svg, sanitize_svg_image,
    sanitize_svg_image_counted, sanitize_svg_with, serialize as serialize_svg,
    verify_output as verify_svg_output,
};

/// What a sanitizer removed (REQ-BLK-8): shown with the block as a count.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SanitizeReport {
    /// Elements removed, with or without their content.
    pub elements: usize,
    /// Attributes removed.
    pub attributes: usize,
    /// CSS declarations removed.
    pub properties: usize,
    /// Links or image sources removed for their scheme or kind.
    pub urls: usize,
}

impl SanitizeReport {
    /// Everything removed.
    pub fn total(&self) -> usize {
        self.elements + self.attributes + self.properties + self.urls
    }

    /// Whether nothing was removed.
    pub fn is_clean(&self) -> bool {
        self.total() == 0
    }

    /// A one-line description for the block's badge, such as
    /// `Removed 3 items: 1 element, 1 attribute, 1 style property`. Empty when clean.
    pub fn summary(&self) -> String {
        if self.is_clean() {
            return String::new();
        }
        let mut parts = Vec::new();
        let mut add = |n: usize, one: &str, many: &str| {
            if n > 0 {
                parts.push(format!("{n} {}", if n == 1 { one } else { many }));
            }
        };
        add(self.elements, "element", "elements");
        add(self.attributes, "attribute", "attributes");
        add(self.properties, "style property", "style properties");
        add(self.urls, "link or image source", "links or image sources");
        let total = self.total();
        format!(
            "Removed {total} {}: {}",
            if total == 1 { "item" } else { "items" },
            parts.join(", ")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_counts_and_describes() {
        assert!(SanitizeReport::default().is_clean());
        assert_eq!(SanitizeReport::default().summary(), "");
        let r = SanitizeReport {
            elements: 1,
            attributes: 2,
            properties: 0,
            urls: 1,
        };
        assert_eq!(r.total(), 4);
        assert_eq!(
            r.summary(),
            "Removed 4 items: 1 element, 2 attributes, 1 link or image source"
        );
        let one = SanitizeReport {
            properties: 1,
            ..Default::default()
        };
        assert_eq!(one.summary(), "Removed 1 item: 1 style property");
    }
}
