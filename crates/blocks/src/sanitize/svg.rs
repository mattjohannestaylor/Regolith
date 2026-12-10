//! The `rg-svg` sanitizer (6.18.5, REQ-BLK-9, REQ-BLK-15, INV-BLK-2), also used for SVG images.
//!
//! Same method as the HTML sanitizer: tokenize, keep only the allowlist while building a tree,
//! write the tree in one canonical form. No script, no animation, no `foreignObject`, no `style`
//! element, no external reference: `href` is `#id` only, except on `image`.

use super::SanitizeReport;
use super::css::{filter_style, is_color};
use super::html::valid_id;
use super::markup::{Mode, Token, Tokenizer};
use super::url::{ImageSrc, MAX_DATA_IMAGE, MAX_DATA_TOTAL, clean_fragment_ref, clean_image_src};
use crate::common::{BlockError, LIMIT_DEPTH, LIMIT_ELEMENTS, LIMIT_SMALL_BYTES, xml_escape};

/// The SVG namespace, always written on the root.
pub const SVG_NS: &str = "http://www.w3.org/2000/svg";

/// Allowed elements (6.18.5). Names are case-sensitive.
pub const SVG_ELEMENTS: [&str; 25] = [
    "svg",
    "g",
    "defs",
    "title",
    "desc",
    "path",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "text",
    "tspan",
    "textPath",
    "linearGradient",
    "radialGradient",
    "stop",
    "clipPath",
    "mask",
    "pattern",
    "symbol",
    "use",
    "marker",
    "image",
];

/// Removed together with their content (6.18.5). Every other element is removed the same way.
pub const SVG_REMOVED_WITH_CONTENT: [&str; 8] = [
    "script",
    "foreignObject",
    "animate",
    "animateMotion",
    "animateTransform",
    "set",
    "style",
    "a",
];

const TEXT_ELEMENTS: [&str; 5] = ["text", "tspan", "textPath", "title", "desc"];

/// Most `use` elements in one drawing: each can multiply what is drawn.
const MAX_USE: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    /// Letters, digits, space, `. , % + - _` only: numbers, lists, keywords.
    Plain,
    Paint,
    Transform,
    UrlRef,
    PathData,
    Points,
    ViewBox,
    FontFamily,
    Id,
    Style,
}

const ATTRS: &[(&str, Class)] = &[
    ("x", Class::Plain),
    ("y", Class::Plain),
    ("width", Class::Plain),
    ("height", Class::Plain),
    ("cx", Class::Plain),
    ("cy", Class::Plain),
    ("r", Class::Plain),
    ("rx", Class::Plain),
    ("ry", Class::Plain),
    ("x1", Class::Plain),
    ("y1", Class::Plain),
    ("x2", Class::Plain),
    ("y2", Class::Plain),
    ("dx", Class::Plain),
    ("dy", Class::Plain),
    ("rotate", Class::Plain),
    ("textLength", Class::Plain),
    ("lengthAdjust", Class::Plain),
    ("preserveAspectRatio", Class::Plain),
    ("fill-opacity", Class::Plain),
    ("fill-rule", Class::Plain),
    ("stroke-width", Class::Plain),
    ("stroke-opacity", Class::Plain),
    ("stroke-linecap", Class::Plain),
    ("stroke-linejoin", Class::Plain),
    ("stroke-miterlimit", Class::Plain),
    ("stroke-dasharray", Class::Plain),
    ("stroke-dashoffset", Class::Plain),
    ("opacity", Class::Plain),
    ("display", Class::Plain),
    ("visibility", Class::Plain),
    ("font-size", Class::Plain),
    ("font-style", Class::Plain),
    ("font-weight", Class::Plain),
    ("text-anchor", Class::Plain),
    ("dominant-baseline", Class::Plain),
    ("alignment-baseline", Class::Plain),
    ("letter-spacing", Class::Plain),
    ("word-spacing", Class::Plain),
    ("text-decoration", Class::Plain),
    ("clip-rule", Class::Plain),
    ("vector-effect", Class::Plain),
    ("shape-rendering", Class::Plain),
    ("text-rendering", Class::Plain),
    ("stop-opacity", Class::Plain),
    ("offset", Class::Plain),
    ("gradientUnits", Class::Plain),
    ("spreadMethod", Class::Plain),
    ("fx", Class::Plain),
    ("fy", Class::Plain),
    ("fr", Class::Plain),
    ("clipPathUnits", Class::Plain),
    ("maskUnits", Class::Plain),
    ("maskContentUnits", Class::Plain),
    ("patternUnits", Class::Plain),
    ("patternContentUnits", Class::Plain),
    ("markerWidth", Class::Plain),
    ("markerHeight", Class::Plain),
    ("markerUnits", Class::Plain),
    ("refX", Class::Plain),
    ("refY", Class::Plain),
    ("orient", Class::Plain),
    ("startOffset", Class::Plain),
    ("method", Class::Plain),
    ("spacing", Class::Plain),
    ("version", Class::Plain),
    ("fill", Class::Paint),
    ("stroke", Class::Paint),
    ("stop-color", Class::Paint),
    ("color", Class::Paint),
    ("transform", Class::Transform),
    ("gradientTransform", Class::Transform),
    ("patternTransform", Class::Transform),
    ("clip-path", Class::UrlRef),
    ("mask", Class::UrlRef),
    ("marker-start", Class::UrlRef),
    ("marker-mid", Class::UrlRef),
    ("marker-end", Class::UrlRef),
    ("d", Class::PathData),
    ("points", Class::Points),
    ("viewBox", Class::ViewBox),
    ("font-family", Class::FontFamily),
    ("id", Class::Id),
    ("style", Class::Style),
];

/// Whether `name` is an allowed attribute (not counting `href` and `xmlns`, which are special).
pub fn is_allowed_attribute(name: &str) -> bool {
    ATTRS.iter().any(|(n, _)| *n == name)
}

fn static_element(name: &str) -> Option<&'static str> {
    SVG_ELEMENTS.iter().copied().find(|t| *t == name)
}

fn static_attr(name: &str) -> Option<(&'static str, Class)> {
    ATTRS.iter().find(|(n, _)| *n == name).copied()
}

/// A node of the sanitized tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SvgNode {
    /// Text inside a text-holding element.
    Text(String),
    /// An allowlisted element.
    Element(SvgElement),
}

/// An allowlisted element.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SvgElement {
    /// The tag, from [`SVG_ELEMENTS`].
    pub tag: &'static str,
    /// Attributes in source order. `href` appears as `href`.
    pub attrs: Vec<(String, String)>,
    /// Children.
    pub children: Vec<SvgNode>,
}

/// The result of sanitizing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SanitizedSvg {
    /// The root `<svg>`.
    pub root: SvgElement,
    /// Canonical serialization, with the namespace on the root.
    pub svg: String,
    /// What was removed.
    pub report: SanitizeReport,
}

fn plain_ok(v: &str) -> bool {
    v.len() <= 200
        && v.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | ',' | '%' | '+' | '-' | '_')
        })
}

fn url_ref(v: &str) -> Option<String> {
    let id = v.trim().strip_prefix("url(#")?.strip_suffix(')')?;
    valid_id(id).then(|| format!("url(#{id})"))
}

fn check_value(class: Class, value: &str) -> Option<String> {
    let v = value.trim();
    match class {
        Class::Plain => (plain_ok(v) && !v.is_empty()).then(|| v.to_string()),
        Class::Paint => {
            if let Some(r) = url_ref(v) {
                return Some(r);
            }
            let lower = v.to_ascii_lowercase();
            (lower == "none" || lower == "currentcolor" || is_color(&lower)).then_some(lower)
        }
        Class::Transform => {
            let ok = !v.is_empty()
                && v.len() <= 400
                && v.chars().all(|c| {
                    c.is_ascii_alphanumeric()
                        || matches!(c, ' ' | '.' | ',' | '(' | ')' | '-' | '+')
                })
                && !v.contains("url");
            ok.then(|| v.to_string())
        }
        Class::UrlRef => {
            if v == "none" {
                Some("none".to_string())
            } else {
                url_ref(v)
            }
        }
        Class::PathData => {
            let ok = !v.is_empty()
                && v.len() <= LIMIT_SMALL_BYTES
                && v.chars().all(|c| {
                    c.is_ascii_digit()
                        || matches!(
                            c,
                            ' ' | '.'
                                | ','
                                | '-'
                                | '+'
                                | 'e'
                                | 'E'
                                | 'M'
                                | 'm'
                                | 'L'
                                | 'l'
                                | 'H'
                                | 'h'
                                | 'V'
                                | 'v'
                                | 'C'
                                | 'c'
                                | 'S'
                                | 's'
                                | 'Q'
                                | 'q'
                                | 'T'
                                | 't'
                                | 'A'
                                | 'a'
                                | 'Z'
                                | 'z'
                        )
                });
            ok.then(|| v.to_string())
        }
        Class::Points | Class::ViewBox => {
            let ok = !v.is_empty()
                && v.len() <= LIMIT_SMALL_BYTES
                && v.chars().all(|c| {
                    c.is_ascii_digit() || matches!(c, ' ' | '.' | ',' | '-' | '+' | 'e' | 'E')
                });
            ok.then(|| v.to_string())
        }
        Class::FontFamily => {
            let items: Vec<String> = v
                .split(',')
                .map(|s| s.trim().to_ascii_lowercase())
                .collect();
            let ok = !items.is_empty()
                && items.len() <= 4
                && items
                    .iter()
                    .all(|i| ["serif", "sans-serif", "monospace", "inherit"].contains(&i.as_str()));
            ok.then(|| items.join(", "))
        }
        Class::Id => valid_id(v).then(|| v.to_string()),
        Class::Style => {
            let r = filter_style(v);
            (!r.css.is_empty()).then_some(r.css)
        }
    }
}

enum Attr {
    Keep(String, String),
    /// Removed because of an unsafe or unsupported URL.
    BadUrl,
    Drop,
}

/// Decide one attribute. `data_budget` is the decoded size still available for `data:` images.
fn clean_attr(tag: &str, name: &str, value: &str, data_budget: &mut usize) -> Attr {
    if name == "href" || name == "xlink:href" {
        return match tag {
            "use" | "linearGradient" | "radialGradient" | "pattern" | "textPath" => {
                match clean_fragment_ref(value) {
                    Some(r) => Attr::Keep("href".into(), r),
                    None => Attr::BadUrl,
                }
            }
            "image" => match clean_image_src(value) {
                Some(ImageSrc::Path(p)) => Attr::Keep("href".into(), p),
                Some(ImageSrc::Data { uri, bytes, .. }) if bytes <= *data_budget => {
                    *data_budget -= bytes;
                    Attr::Keep("href".into(), uri)
                }
                _ => Attr::BadUrl,
            },
            _ => Attr::BadUrl,
        };
    }
    match static_attr(name) {
        Some((n, class)) => match check_value(class, value) {
            Some(v) => Attr::Keep(n.to_string(), v),
            None => Attr::Drop,
        },
        None => Attr::Drop,
    }
}

struct Builder {
    stack: Vec<SvgElement>,
    report: SanitizeReport,
    elements: usize,
    uses: usize,
    data_budget: usize,
    root: Option<SvgElement>,
}

impl Builder {
    fn close_top(&mut self) {
        if let Some(done) = self.stack.pop() {
            match self.stack.last_mut() {
                Some(parent) => parent.children.push(SvgNode::Element(done)),
                None => self.root = Some(done),
            }
        }
    }
}

/// Sanitize the source of an `rg-svg` block (16 KB limit).
pub fn sanitize_svg(source: &str) -> Result<SanitizedSvg, BlockError> {
    sanitize_svg_with(source, LIMIT_SMALL_BYTES)
}

/// Sanitize an SVG that is an image (a vault file or a `data:` URI): the size limit is the image
/// limit instead of the block limit. `None` when it cannot be drawn.
pub fn sanitize_svg_image(source: &str) -> Option<String> {
    sanitize_svg_image_counted(source).map(|(svg, _)| svg)
}

/// As [`sanitize_svg_image`], and with the number of things removed, so that an SVG embedded in
/// `img[src]` is counted in the HTML report (REQ-BLK-8).
pub fn sanitize_svg_image_counted(source: &str) -> Option<(String, usize)> {
    sanitize_svg_with(source, MAX_DATA_IMAGE).ok().map(|s| {
        let removed = s.report.total();
        (s.svg, removed)
    })
}

/// Sanitize with an explicit size limit in bytes.
pub fn sanitize_svg_with(source: &str, max_bytes: usize) -> Result<SanitizedSvg, BlockError> {
    if source.len() > max_bytes {
        return Err(BlockError::whole(format!(
            "the SVG is larger than {} KB",
            max_bytes / 1024
        )));
    }
    let mut b = Builder {
        stack: Vec::new(),
        report: SanitizeReport::default(),
        elements: 0,
        uses: 0,
        data_budget: MAX_DATA_TOTAL,
        root: None,
    };
    let mut tk = Tokenizer::new(source, Mode::Xml);
    while let Some(token) = tk.next() {
        match token {
            Token::Text(t) => {
                if let Some(top) = b.stack.last_mut()
                    && TEXT_ELEMENTS.contains(&top.tag)
                    && !t.is_empty()
                {
                    match top.children.last_mut() {
                        Some(SvgNode::Text(last)) => last.push_str(&t),
                        _ => top.children.push(SvgNode::Text(t)),
                    }
                }
            }
            Token::Start {
                name,
                attrs,
                self_closing,
                dropped_attrs,
            } => {
                b.report.attributes += dropped_attrs;
                if b.stack.is_empty() {
                    if b.root.is_some() {
                        break; // nothing after the root element is read
                    }
                    if name != "svg" {
                        return Err(BlockError::whole(
                            "this is not an SVG document: the first element must be <svg>",
                        ));
                    }
                }
                let Some(tag) = static_element(&name) else {
                    b.report.elements += 1;
                    if !self_closing {
                        tk.skip_content(&name);
                    }
                    continue;
                };
                b.elements += 1;
                if b.elements > LIMIT_ELEMENTS {
                    return Err(BlockError::whole("the SVG has more than 2,000 elements"));
                }
                if tag == "use" {
                    b.uses += 1;
                    if b.uses > MAX_USE {
                        return Err(BlockError::whole("the SVG has more than 64 <use> elements"));
                    }
                }
                if b.stack.len() + 1 > LIMIT_DEPTH {
                    return Err(BlockError::whole("nesting is deeper than 32 levels"));
                }
                let mut kept: Vec<(String, String)> = Vec::new();
                for (n, v) in attrs {
                    if n == "xmlns" {
                        if !(tag == "svg" && b.stack.is_empty() && v == SVG_NS) {
                            b.report.attributes += 1;
                        }
                        continue;
                    }
                    match clean_attr(tag, &n, &v, &mut b.data_budget) {
                        Attr::Keep(k, val) => {
                            if kept.iter().any(|(e, _)| *e == k) {
                                b.report.attributes += 1; // xlink:href after href, for instance
                            } else {
                                kept.push((k, val));
                            }
                        }
                        Attr::BadUrl => b.report.urls += 1,
                        Attr::Drop => b.report.attributes += 1,
                    }
                }
                b.stack.push(SvgElement {
                    tag,
                    attrs: kept,
                    children: Vec::new(),
                });
                if self_closing {
                    b.close_top();
                    if b.stack.is_empty() {
                        break;
                    }
                }
            }
            Token::End { name } => {
                if let Some(depth) = b.stack.iter().rposition(|e| e.tag == name) {
                    while b.stack.len() > depth {
                        b.close_top();
                    }
                    if b.stack.is_empty() {
                        break;
                    }
                }
            }
        }
    }
    while !b.stack.is_empty() {
        b.close_top();
    }
    let Some(root) = b.root else {
        return Err(BlockError::whole(
            "this is not an SVG document: no <svg> element",
        ));
    };
    let svg = serialize(&root);
    Ok(SanitizedSvg {
        root,
        svg,
        report: b.report,
    })
}

/// Canonical serialization: the namespace first on the root, double quotes, `/>` for empty
/// elements, text escaped.
pub fn serialize(root: &SvgElement) -> String {
    let mut out = String::new();
    write_element(root, true, &mut out);
    out
}

fn write_element(e: &SvgElement, is_root: bool, out: &mut String) {
    out.push('<');
    out.push_str(e.tag);
    if is_root {
        out.push_str(" xmlns=\"");
        out.push_str(SVG_NS);
        out.push('"');
    }
    for (k, v) in &e.attrs {
        out.push(' ');
        out.push_str(k);
        out.push_str("=\"");
        out.push_str(&xml_escape(v));
        out.push('"');
    }
    if e.children.is_empty() {
        out.push_str("/>");
        return;
    }
    out.push('>');
    for c in &e.children {
        match c {
            SvgNode::Text(t) => out.push_str(&xml_escape(t)),
            SvgNode::Element(child) => write_element(child, false, out),
        }
    }
    out.push_str("</");
    out.push_str(e.tag);
    out.push('>');
}

/// Check, independently of the builder, that serialized output holds only the allowlist
/// (INV-BLK-2): known elements, known attributes whose values are unchanged when filtered again,
/// `href` as allowed, one root, balanced tags, bounded depth.
pub fn verify_output(svg: &str) -> Result<(), String> {
    let mut open: Vec<String> = Vec::new();
    let mut roots = 0usize;
    let mut elements = 0usize;
    let mut uses = 0usize;
    for t in Tokenizer::new(svg, Mode::Xml) {
        match t {
            Token::Text(text) => match open.last() {
                None if text.trim().is_empty() => {}
                Some(top) if TEXT_ELEMENTS.contains(&top.as_str()) => {}
                _ => return Err("text outside a text element".into()),
            },
            Token::Start {
                name,
                attrs,
                self_closing,
                dropped_attrs,
            } => {
                if dropped_attrs > 0 {
                    return Err("too many attributes".into());
                }
                if static_element(&name).is_none() {
                    return Err(format!("element `{name}` is not allowlisted"));
                }
                if open.is_empty() {
                    roots += 1;
                    if roots > 1 || name != "svg" {
                        return Err("the root must be a single <svg>".into());
                    }
                }
                elements += 1;
                if name == "use" {
                    uses += 1;
                }
                for (k, v) in &attrs {
                    if k == "xmlns" {
                        if !(open.is_empty() && v == SVG_NS) {
                            return Err("xmlns is only for the root".into());
                        }
                        continue;
                    }
                    if k == "xlink:href" {
                        return Err("xlink:href is never written".into());
                    }
                    let mut budget = MAX_DATA_TOTAL;
                    match clean_attr(&name, k, v, &mut budget) {
                        Attr::Keep(k2, v2) if &k2 == k && &v2 == v => {}
                        _ => {
                            return Err(format!(
                                "attribute `{k}` on `{name}` is not allowlisted: {v}"
                            ));
                        }
                    }
                }
                if !self_closing {
                    open.push(name);
                    if open.len() > LIMIT_DEPTH {
                        return Err("nesting is too deep".into());
                    }
                }
            }
            Token::End { name } => match open.pop() {
                Some(top) if top == name => {}
                _ => return Err(format!("unbalanced end tag `{name}`")),
            },
        }
    }
    if !open.is_empty() {
        return Err("an element is never closed".into());
    }
    if roots != 1 {
        return Err("there must be exactly one root".into());
    }
    if elements > LIMIT_ELEMENTS || uses > MAX_USE {
        return Err("too many elements".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(s: &str) -> SanitizedSvg {
        sanitize_svg(s).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn the_element_lists_are_the_specification_lists() {
        assert_eq!(SVG_ELEMENTS.len(), 25);
        for t in [
            "svg",
            "g",
            "path",
            "textPath",
            "linearGradient",
            "clipPath",
            "use",
            "image",
            "marker",
        ] {
            assert!(SVG_ELEMENTS.contains(&t), "{t}");
        }
        for t in [
            "script",
            "foreignObject",
            "style",
            "animate",
            "set",
            "a",
            "switch",
            "filter",
            "feGaussianBlur",
            "iframe",
        ] {
            assert!(!SVG_ELEMENTS.contains(&t), "{t}");
        }
        assert_eq!(SVG_REMOVED_WITH_CONTENT.len(), 8);
    }

    #[test]
    fn a_plain_drawing_passes_in_canonical_form() {
        let r = clean(
            "<svg viewBox=\"0 0 10 10\" width=\"100\"><rect x=\"1\" y=\"1\" width=\"8\" height=\"8\" fill=\"RED\" stroke=\"#000\"/><circle cx=\"5\" cy=\"5\" r=\"2\" fill=\"none\"/><text x=\"1\" y=\"9\" font-family=\"Serif\">Hi &amp; <tspan>bye</tspan></text></svg>",
        );
        assert_eq!(
            r.svg,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\" width=\"100\"><rect x=\"1\" y=\"1\" width=\"8\" height=\"8\" fill=\"red\" stroke=\"#000\"/><circle cx=\"5\" cy=\"5\" r=\"2\" fill=\"none\"/><text x=\"1\" y=\"9\" font-family=\"serif\">Hi &amp; <tspan>bye</tspan></text></svg>"
        );
        assert!(r.report.is_clean(), "{:?}", r.report);
        assert_eq!(verify_output(&r.svg), Ok(()));
    }

    #[test]
    fn scripts_animation_foreign_objects_styles_links_and_unknown_elements_go_with_their_content() {
        for body in [
            "<script>alert(1)</script>",
            "<foreignObject><div xmlns=\"http://www.w3.org/1999/xhtml\">x</div></foreignObject>",
            "<animate attributeName=\"x\" to=\"5\"/>",
            "<animateTransform/><animateMotion><mpath/></animateMotion>",
            "<set to=\"1\"/>",
            "<style>rect{fill:red}</style>",
            "<a href=\"https://x\"><rect/></a>",
            "<switch><g/></switch>",
            "<filter><feGaussianBlur/></filter>",
            "<iframe src=\"x\"/>",
            "<image/><script>x</script>",
        ] {
            let r = clean(&format!("<svg>{body}</svg>"));
            assert!(
                !r.svg.contains("script")
                    && !r.svg.contains("foreignObject")
                    && !r.svg.contains("animate")
                    && !r.svg.contains("<style"),
                "{body}: {}",
                r.svg
            );
            assert!(r.report.elements >= 1, "{body}");
            assert_eq!(verify_output(&r.svg), Ok(()), "{body}");
        }
        assert_eq!(
            clean("<svg><g><script>x</script><rect/></g></svg>").svg,
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><g><rect/></g></svg>"
        );
    }

    #[test]
    fn event_handlers_and_unknown_attributes_are_removed_and_counted() {
        let r = clean(
            "<svg onload=\"x()\"><rect onclick=\"x()\" class=\"a\" filter=\"url(#f)\" cursor=\"pointer\" x=\"1\"/></svg>",
        );
        assert_eq!(
            r.svg,
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect x=\"1\"/></svg>"
        );
        assert_eq!(r.report.attributes, 5);
    }

    #[test]
    fn href_is_a_fragment_except_on_image() {
        let r = clean(
            "<svg><defs><g id=\"a\"/></defs><use href=\"#a\"/><use xlink:href=\"#a\"/><use href=\"https://x/y.svg#a\"/><use href=\"data:image/svg+xml;base64,AAAA\"/><linearGradient id=\"g1\" href=\"#g0\"/></svg>",
        );
        assert_eq!(r.svg.matches("href=\"#a\"").count(), 2);
        assert_eq!(r.report.urls, 2);
        assert!(r.svg.contains("<linearGradient id=\"g1\" href=\"#g0\"/>"));
        let r = clean(
            "<svg><image href=\"pics/a.png\" width=\"4\"/><image href=\"http://x/a.png\"/><image href=\"//x/a.png\"/></svg>",
        );
        assert!(r.svg.contains("<image href=\"pics/a.png\" width=\"4\"/>"));
        assert_eq!(r.report.urls, 2);
        let r = clean("<svg><path href=\"#a\" d=\"M0 0\"/><rect href=\"x.png\"/></svg>");
        assert_eq!(r.report.urls, 2);
    }

    #[test]
    fn paint_and_references_allow_only_colors_and_local_urls() {
        let r = clean(
            "<svg><rect fill=\"url(#g)\" stroke=\"url(#g) red\" clip-path=\"url(#c)\" mask=\"url(http://x/m.svg#m)\" marker-end=\"url(#m)\"/><path fill=\"javascript:x\" stroke=\"url(data:x)\" d=\"M 0 0 L 5 5 Z\"/></svg>",
        );
        assert!(r.svg.contains("fill=\"url(#g)\""));
        assert!(
            r.svg.contains("clip-path=\"url(#c)\"") && r.svg.contains("marker-end=\"url(#m)\"")
        );
        // The root carries the SVG namespace, which is itself an http URL; the check is for the removed values.
        assert!(
            !r.svg.contains("http://x")
                && !r.svg.contains("javascript")
                && !r.svg.contains("data:x")
        );
        assert_eq!(r.report.attributes, 4);
        assert!(r.svg.contains("d=\"M 0 0 L 5 5 Z\""));
        assert_eq!(verify_output(&r.svg), Ok(()));
    }

    #[test]
    fn path_data_points_and_transforms_have_strict_grammars() {
        let r = clean(
            "<svg><path d=\"M0,0 C1 2 3 4 5 6 a1 1 0 0 1 2 2z\" transform=\"translate(1 2) rotate(45)\"/><path d=\"M0 0 <script>\"/><polygon points=\"0,0 5,5 10,0\"/><polygon points=\"0,0 x\"/><g transform=\"url(#x)\"/></svg>",
        );
        assert_eq!(r.report.attributes, 3);
        assert!(r.svg.contains("transform=\"translate(1 2) rotate(45)\""));
    }

    #[test]
    fn style_attributes_follow_the_html_css_filter() {
        let r = clean("<svg><rect style=\"color:red;fill:blue;position:fixed\"/></svg>");
        assert_eq!(
            r.svg,
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect style=\"color:red\"/></svg>"
        );
        let r = clean("<svg><rect style=\"fill:blue\"/></svg>");
        assert_eq!(
            r.svg,
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect/></svg>"
        );
    }

    #[test]
    fn doctype_entities_cdata_comments_and_prolog_never_expand() {
        let src = "<?xml version=\"1.0\"?><!DOCTYPE svg [<!ENTITY a \"<script>x</script>\">]><!-- c --><svg><text>&a;<![CDATA[<b>]]></text></svg>";
        let r = clean(src);
        assert_eq!(
            r.svg,
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><text>&amp;a;&lt;b&gt;</text></svg>"
        );
        assert_eq!(verify_output(&r.svg), Ok(()));
    }

    #[test]
    fn only_the_first_svg_root_is_read_and_a_non_svg_is_an_error() {
        let r = clean("<svg><rect/></svg><svg><circle/></svg>trailing");
        assert_eq!(
            r.svg,
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><rect/></svg>"
        );
        assert!(sanitize_svg("<html><body/></html>").is_err());
        assert!(sanitize_svg("just text").is_err());
        assert!(sanitize_svg("").is_err());
        assert_eq!(
            clean("<svg xmlns=\"http://evil.example/\"/>")
                .report
                .attributes,
            1
        );
        assert_eq!(
            clean("<svg xmlns=\"http://www.w3.org/2000/svg\"/>")
                .report
                .attributes,
            0
        );
    }

    #[test]
    fn text_outside_text_elements_is_dropped() {
        assert_eq!(
            clean("<svg>loose<g>more<text>kept</text></g></svg>").svg,
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><g><text>kept</text></g></svg>"
        );
    }

    #[test]
    fn limits_are_errors_that_draw_nothing() {
        assert_eq!(
            sanitize_svg(&format!("<svg>{}</svg>", " ".repeat(16 * 1024)))
                .unwrap_err()
                .message,
            "the SVG is larger than 16 KB"
        );
        assert!(
            sanitize_svg(&format!("<svg>{}</svg>", "<g/>".repeat(2000))).is_err(),
            "2,001 elements with the root"
        );
        assert!(sanitize_svg(&format!("<svg>{}</svg>", "<g/>".repeat(1999))).is_ok());
        let deep = format!("<svg>{}{}</svg>", "<g>".repeat(31), "</g>".repeat(31));
        assert!(sanitize_svg(&deep).is_ok());
        let deeper = format!("<svg>{}{}</svg>", "<g>".repeat(32), "</g>".repeat(32));
        assert_eq!(
            sanitize_svg(&deeper).unwrap_err().message,
            "nesting is deeper than 32 levels"
        );
        assert!(sanitize_svg(&format!("<svg>{}</svg>", "<use href=\"#a\"/>".repeat(65))).is_err());
        assert!(sanitize_svg(&format!("<svg>{}</svg>", "<use href=\"#a\"/>".repeat(64))).is_ok());
    }

    #[test]
    fn svg_images_may_be_larger_than_a_block() {
        let big = format!("<svg><text>{}</text></svg>", "x".repeat(40 * 1024));
        assert!(sanitize_svg(&big).is_err());
        assert!(sanitize_svg_image(&big).is_some());
        assert!(
            sanitize_svg_image("<svg><script>x</script></svg>")
                .is_some_and(|s| !s.contains("script"))
        );
        assert_eq!(sanitize_svg_image("not svg"), None);
    }

    #[test]
    fn output_is_idempotent_and_the_verifier_rejects_what_is_never_written() {
        let once = clean(
            "<svg viewBox=\"0 0 5 5\" onload=\"x\"><defs><linearGradient id=\"g\"><stop offset=\"0\" stop-color=\"red\"/></linearGradient></defs><rect fill=\"url(#g)\" width=\"5\" height=\"5\"/></svg>",
        );
        let twice = clean(&once.svg);
        assert_eq!(once.svg, twice.svg);
        assert!(twice.report.is_clean());
        for bad in [
            "<svg xmlns=\"http://www.w3.org/2000/svg\"><script/></svg>",
            "<svg xmlns=\"http://www.w3.org/2000/svg\" onload=\"x\"/>",
            "<g/>",
            "<svg><rect fill=\"url(http://x)\"/></svg>",
            "<svg><use xlink:href=\"#a\"/></svg>",
            "<svg><g></svg>",
            "<svg/><svg/>",
            "<svg><rect class=\"a\"/></svg>",
            // D295: text nodes are never written by the sanitizer; the verifier must
            // reject them (parity with the HTML verifier, md-deep hunk 10).
            "<svg><g>text</g></svg>",
            "<svg>text</svg>",
            "text<svg/>",
        ] {
            assert!(verify_output(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn hostile_input_never_panics_and_always_verifies() {
        let pieces = [
            "<svg>",
            "</svg>",
            "<g>",
            "</g>",
            "<rect ",
            "<use ",
            "<script>",
            "</script>",
            "href=\"",
            "#a",
            "\"",
            "'",
            "=",
            "fill=",
            "url(",
            ")",
            "<!--",
            "-->",
            "<![CDATA[",
            "]]>",
            "<!DOCTYPE",
            "[",
            "]>",
            "&",
            ";",
            "d=\"M0 0\"",
            "style=\"",
            "color:red",
            "<text>",
            "</text>",
            " ",
            "/>",
            ">",
            "<",
            "é",
            "\u{0}",
        ];
        let mut state: u64 = 0x0F0F_1234_ABCD_9876;
        for _ in 0..3000 {
            let mut s = String::from("<svg>");
            for _ in 0..(state % 40 + 1) {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                s.push_str(pieces[(state % pieces.len() as u64) as usize]);
            }
            if let Ok(r) = sanitize_svg(&s) {
                assert_eq!(verify_output(&r.svg), Ok(()), "{s:?} gave {:?}", r.svg);
            }
        }
    }
}
