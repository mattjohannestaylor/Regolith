//! The `rg-html` sanitizer (6.18.4, REQ-BLK-8, REQ-BLK-15, INV-BLK-2).
//!
//! The source is read by the tolerant tokenizer, filtered through the allowlist while the tree is
//! built, and written out by [`serialize`] in one canonical form. Disallowed parts are removed,
//! never repaired, and counted in a [`SanitizeReport`]. The returned tree is the only thing the
//! layout sees; the source text is dropped.

use super::SanitizeReport;
use super::css::filter_style;
use super::markup::{Mode, Token, Tokenizer};
use super::url::{ImageSrc, MAX_DATA_TOTAL, clean_href, clean_image_src};
use crate::common::{BlockError, LIMIT_DEPTH, LIMIT_ELEMENTS, LIMIT_HTML_BYTES, xml_escape};

/// The elements of the subset (6.18.4).
pub const HTML_ELEMENTS: [&str; 49] = [
    "div",
    "span",
    "p",
    "br",
    "hr",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "ul",
    "ol",
    "li",
    "dl",
    "dt",
    "dd",
    "table",
    "caption",
    "colgroup",
    "col",
    "thead",
    "tbody",
    "tfoot",
    "tr",
    "th",
    "td",
    "strong",
    "b",
    "em",
    "i",
    "u",
    "s",
    "code",
    "kbd",
    "samp",
    "pre",
    "blockquote",
    "sub",
    "sup",
    "small",
    "mark",
    "abbr",
    "a",
    "img",
    "figure",
    "figcaption",
    "details",
    "summary",
];

/// Elements removed together with everything inside them.
pub const HTML_REMOVED_WITH_CONTENT: [&str; 29] = [
    "script", "style", "iframe", "object", "embed", "applet", "form", "input", "button", "select",
    "textarea", "label", "link", "meta", "base", "template", "noscript", "svg", "math", "audio",
    "video", "source", "track", "canvas", "head", "title", "frame", "frameset", "portal",
];

/// Elements that never have an end tag.
const VOID: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// A node of the sanitized tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HtmlNode {
    /// Text, decoded.
    Text(String),
    /// An allowlisted element.
    Element(HtmlElement),
}

/// An allowlisted element with its allowlisted attributes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HtmlElement {
    /// The tag, from [`HTML_ELEMENTS`].
    pub tag: &'static str,
    /// Attributes other than `style`, in source order, values decoded.
    pub attrs: Vec<(&'static str, String)>,
    /// The filtered `style` in canonical form, or empty.
    pub style: String,
    /// Children.
    pub children: Vec<HtmlNode>,
}

impl HtmlElement {
    /// The value of an attribute.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// The result of sanitizing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SanitizedHtml {
    /// The tree, ready for layout.
    pub nodes: Vec<HtmlNode>,
    /// The canonical serialization of the tree.
    pub html: String,
    /// What was removed (REQ-BLK-8).
    pub report: SanitizeReport,
}

fn static_tag(name: &str) -> Option<&'static str> {
    HTML_ELEMENTS.iter().copied().find(|t| *t == name)
}

fn is_void(name: &str) -> bool {
    VOID.contains(&name)
}

fn should_close(top: &str, new: &str) -> bool {
    match new {
        "li" => top == "li",
        "dt" | "dd" => top == "dt" || top == "dd",
        "tr" => matches!(top, "td" | "th" | "tr"),
        "td" | "th" => matches!(top, "td" | "th"),
        "thead" | "tbody" | "tfoot" => {
            matches!(top, "td" | "th" | "tr" | "thead" | "tbody" | "tfoot")
        }
        "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol" | "dl" | "table"
        | "blockquote" | "pre" | "hr" | "figure" | "details" => top == "p",
        _ => false,
    }
}

fn valid_lang(v: &str) -> bool {
    !v.is_empty() && v.len() <= 35 && v.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

pub(crate) fn valid_id(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 64
        && v.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '.' | '-'))
}

fn int_in(v: &str, lo: i64, hi: i64) -> Option<String> {
    let t = v.trim();
    if t.is_empty() || t.len() > 6 || !t.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
        return None;
    }
    let n: i64 = t.parse().ok()?;
    (lo..=hi).contains(&n).then(|| n.to_string())
}

fn dimension(v: &str) -> Option<String> {
    let t = v.trim().to_ascii_lowercase();
    let (digits, suffix) = if let Some(d) = t.strip_suffix("px") {
        (d, "")
    } else if let Some(d) = t.strip_suffix('%') {
        (d, "%")
    } else {
        (t.as_str(), "")
    };
    int_in(digits, 1, 10_000).map(|n| format!("{n}{suffix}"))
}

struct Builder {
    stack: Vec<HtmlElement>,
    root: Vec<HtmlNode>,
    report: SanitizeReport,
    elements: usize,
    data_bytes: usize,
}

impl Builder {
    fn push_node(&mut self, node: HtmlNode) {
        let target = match self.stack.last_mut() {
            Some(top) => &mut top.children,
            None => &mut self.root,
        };
        if let (HtmlNode::Text(add), Some(HtmlNode::Text(last))) = (&node, target.last_mut()) {
            last.push_str(add);
            return;
        }
        target.push(node);
    }

    fn close_top(&mut self) {
        if let Some(done) = self.stack.pop() {
            self.push_node(HtmlNode::Element(done));
        }
    }

    fn count_element(&mut self) -> Result<(), BlockError> {
        self.elements += 1;
        if self.elements > LIMIT_ELEMENTS {
            return Err(BlockError::whole("the block has more than 2,000 elements"));
        }
        Ok(())
    }

    fn attributes(
        &mut self,
        tag: &'static str,
        attrs: Vec<(String, String)>,
    ) -> (Vec<(&'static str, String)>, String) {
        let mut out: Vec<(&'static str, String)> = Vec::new();
        let mut style = String::new();
        for (name, value) in attrs {
            let kept: Option<(&'static str, String)> = match (name.as_str(), tag) {
                ("title", _) if value.len() <= 1000 => Some(("title", value)),
                ("lang", _) if valid_lang(&value) => Some(("lang", value)),
                ("dir", _)
                    if matches!(value.to_ascii_lowercase().as_str(), "ltr" | "rtl" | "auto") =>
                {
                    Some(("dir", value.to_ascii_lowercase()))
                }
                ("id", _) if valid_id(&value) => Some(("id", value)),
                ("colspan", "td" | "th") => int_in(&value, 1, 1000).map(|v| ("colspan", v)),
                ("rowspan", "td" | "th") => int_in(&value, 1, 1000).map(|v| ("rowspan", v)),
                ("scope", "td" | "th")
                    if matches!(
                        value.to_ascii_lowercase().as_str(),
                        "col" | "row" | "colgroup" | "rowgroup"
                    ) =>
                {
                    Some(("scope", value.to_ascii_lowercase()))
                }
                ("start", "ol") => int_in(&value, -100_000, 100_000).map(|v| ("start", v)),
                ("reversed", "ol") => Some(("reversed", String::new())),
                ("open", "details") => Some(("open", String::new())),
                ("href", "a") => match clean_href(&value) {
                    Some(h) => Some(("href", h)),
                    None => {
                        self.report.urls += 1;
                        continue;
                    }
                },
                ("src", "img") => match clean_image_src(&value) {
                    Some(ImageSrc::Path(p)) => Some(("src", p)),
                    Some(ImageSrc::Data {
                        uri,
                        bytes,
                        removed,
                    }) if self.data_bytes + bytes <= MAX_DATA_TOTAL => {
                        self.data_bytes += bytes;
                        self.report.attributes += removed;
                        Some(("src", uri))
                    }
                    _ => {
                        self.report.urls += 1;
                        continue;
                    }
                },
                ("alt", "img") if value.len() <= 1000 => Some(("alt", value)),
                ("width", "img") => dimension(&value).map(|v| ("width", v)),
                ("height", "img") => dimension(&value).map(|v| ("height", v)),
                ("style", _) => {
                    let r = filter_style(&value);
                    self.report.properties += r.removed;
                    style = r.css;
                    continue;
                }
                _ => None,
            };
            match kept {
                Some(kv) => out.push(kv),
                None => self.report.attributes += 1,
            }
        }
        (out, style)
    }
}

/// Sanitize the source of an `rg-html` block.
pub fn sanitize_html(source: &str) -> Result<SanitizedHtml, BlockError> {
    if source.len() > LIMIT_HTML_BYTES {
        return Err(BlockError::whole("the block is larger than 64 KB"));
    }
    let mut b = Builder {
        stack: Vec::new(),
        root: Vec::new(),
        report: SanitizeReport::default(),
        elements: 0,
        data_bytes: 0,
    };
    let mut tk = Tokenizer::new(source, Mode::Html);
    while let Some(token) = tk.next() {
        match token {
            Token::Text(t) => {
                if !t.is_empty() {
                    b.push_node(HtmlNode::Text(t));
                }
            }
            Token::Start {
                name,
                attrs,
                self_closing,
                dropped_attrs,
            } => {
                b.report.attributes += dropped_attrs;
                if HTML_REMOVED_WITH_CONTENT.contains(&name.as_str()) {
                    b.report.elements += 1;
                    if !self_closing && !is_void(&name) {
                        tk.skip_content(&name);
                    }
                    continue;
                }
                let Some(tag) = static_tag(&name) else {
                    b.report.elements += 1; // unknown: the tag goes, what it holds stays
                    continue;
                };
                while let Some(top) = b.stack.last() {
                    if should_close(top.tag, tag) {
                        b.close_top();
                    } else {
                        break;
                    }
                }
                b.count_element()?;
                let (attrs, style) = b.attributes(tag, attrs);
                let element = HtmlElement {
                    tag,
                    attrs,
                    style,
                    children: Vec::new(),
                };
                if is_void(tag) {
                    b.push_node(HtmlNode::Element(element));
                } else {
                    if b.stack.len() + 1 > LIMIT_DEPTH {
                        return Err(BlockError::whole("nesting is deeper than 32 levels"));
                    }
                    b.stack.push(element);
                }
            }
            Token::End { name } => {
                let Some(tag) = static_tag(&name) else {
                    continue;
                };
                if is_void(tag) {
                    continue;
                }
                if let Some(depth) = b.stack.iter().rposition(|e| e.tag == tag) {
                    while b.stack.len() > depth {
                        b.close_top();
                    }
                }
            }
        }
    }
    while !b.stack.is_empty() {
        b.close_top();
    }
    let html = serialize(&b.root);
    Ok(SanitizedHtml {
        nodes: b.root,
        html,
        report: b.report,
    })
}

/// The canonical serialization of a tree: lower-case names, double-quoted attributes, `<br/>` for
/// void elements, text escaped.
pub fn serialize(nodes: &[HtmlNode]) -> String {
    let mut out = String::new();
    write_nodes(nodes, &mut out);
    out
}

fn write_nodes(nodes: &[HtmlNode], out: &mut String) {
    for n in nodes {
        match n {
            HtmlNode::Text(t) => out.push_str(&xml_escape(t)),
            HtmlNode::Element(e) => {
                out.push('<');
                out.push_str(e.tag);
                for (k, v) in &e.attrs {
                    out.push(' ');
                    out.push_str(k);
                    out.push_str("=\"");
                    out.push_str(&xml_escape(v));
                    out.push('"');
                }
                if !e.style.is_empty() {
                    out.push_str(" style=\"");
                    out.push_str(&xml_escape(&e.style));
                    out.push('"');
                }
                if is_void(e.tag) {
                    out.push_str("/>");
                } else {
                    out.push('>');
                    write_nodes(&e.children, out);
                    out.push_str("</");
                    out.push_str(e.tag);
                    out.push('>');
                }
            }
        }
    }
}

fn attribute_allowed(tag: &str, name: &str) -> bool {
    match name {
        "title" | "lang" | "dir" | "id" | "style" => true,
        "colspan" | "rowspan" | "scope" => matches!(tag, "td" | "th"),
        "start" | "reversed" => tag == "ol",
        "href" => tag == "a",
        "src" | "alt" | "width" | "height" => tag == "img",
        "open" => tag == "details",
        _ => false,
    }
}

/// Check, independently of the builder, that serialized output holds only allowlisted elements,
/// attributes, values, URLs and properties (INV-BLK-2). Reads the output with the tokenizer and
/// applies the validators again; a value that would change when filtered again is a failure.
pub fn verify_output(html: &str) -> Result<(), String> {
    let mut depth = 0usize;
    let mut open: Vec<String> = Vec::new();
    let mut elements = 0usize;
    for t in Tokenizer::new(html, Mode::Html) {
        match t {
            Token::Text(_) => {}
            Token::Start {
                name,
                attrs,
                self_closing,
                dropped_attrs,
            } => {
                if dropped_attrs > 0 {
                    return Err("too many attributes".into());
                }
                if static_tag(&name).is_none() {
                    return Err(format!("element `{name}` is not allowlisted"));
                }
                elements += 1;
                for (k, v) in &attrs {
                    if !attribute_allowed(&name, k) {
                        return Err(format!("attribute `{k}` is not allowed on `{name}`"));
                    }
                    let ok = match k.as_str() {
                        "href" => clean_href(v).as_deref() == Some(v.as_str()),
                        "src" => match clean_image_src(v) {
                            Some(ImageSrc::Path(p)) => &p == v,
                            Some(ImageSrc::Data { uri, .. }) => &uri == v,
                            None => false,
                        },
                        "style" => {
                            let r = filter_style(v);
                            r.removed == 0 && &r.css == v
                        }
                        "lang" => valid_lang(v),
                        "id" => valid_id(v),
                        "dir" => matches!(v.as_str(), "ltr" | "rtl" | "auto"),
                        "title" => v.len() <= 1000,
                        "colspan" => int_in(v, 1, 1000).as_deref() == Some(v.as_str()),
                        "rowspan" => int_in(v, 1, 1000).as_deref() == Some(v.as_str()),
                        "scope" => matches!(v.as_str(), "col" | "row" | "colgroup" | "rowgroup"),
                        "start" => int_in(v, -100_000, 100_000).as_deref() == Some(v.as_str()),
                        "reversed" | "open" => v.is_empty(),
                        "alt" => v.len() <= 1000,
                        "width" | "height" => dimension(v).as_deref() == Some(v.as_str()),
                        _ => true,
                    };
                    if !ok {
                        return Err(format!(
                            "the value of `{k}` on `{name}` is not allowlisted: {v}"
                        ));
                    }
                }
                if !self_closing && !is_void(&name) {
                    depth += 1;
                    open.push(name);
                    if depth > LIMIT_DEPTH {
                        return Err("nesting is too deep".into());
                    }
                }
            }
            Token::End { name } => match open.pop() {
                Some(top) if top == name => depth -= 1,
                _ => return Err(format!("unbalanced end tag `{name}`")),
            },
        }
    }
    if !open.is_empty() {
        return Err("an element is never closed".into());
    }
    if elements > LIMIT_ELEMENTS {
        return Err("too many elements".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(s: &str) -> SanitizedHtml {
        sanitize_html(s).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn the_element_list_is_the_specification_list() {
        let listed: Vec<&str> = HTML_ELEMENTS.to_vec();
        assert_eq!(listed.len(), 49);
        for t in [
            "div",
            "span",
            "details",
            "summary",
            "figcaption",
            "kbd",
            "samp",
            "abbr",
        ] {
            assert!(listed.contains(&t), "{t}");
        }
        for t in [
            "script", "style", "iframe", "form", "input", "button", "svg", "video", "center",
            "font", "marquee", "section",
        ] {
            assert!(!listed.contains(&t), "{t}");
        }
    }

    #[test]
    fn allowed_markup_passes_through_in_canonical_form() {
        let r = clean(
            "<DIV Title='T' style='color:RED'><P>Hello <B>big</B> &amp; <a href=\"#x\">link</a><br></P><img src=\"a/b.png\" alt=\"A\" width=\"10px\"></DIV>",
        );
        assert_eq!(
            r.html,
            "<div title=\"T\" style=\"color:red\"><p>Hello <b>big</b> &amp; <a href=\"#x\">link</a><br/></p><img src=\"a/b.png\" alt=\"A\" width=\"10\"/></div>"
        );
        assert!(r.report.is_clean(), "{:?}", r.report);
        assert_eq!(verify_output(&r.html), Ok(()));
    }

    #[test]
    fn scripts_styles_forms_and_the_other_removed_elements_go_with_their_content() {
        for (src, left) in [
            ("a<script>alert(1)</script>b", "ab"),
            ("a<style>p{color:red}</style>b", "ab"),
            ("a<iframe src=x><p>in</p></iframe>b", "ab"),
            ("a<form><input name=x><button>go</button></form>b", "ab"),
            ("a<svg><script>x</script><circle/></svg>b", "ab"),
            ("a<math><mi>x</mi></math>b", "ab"),
            ("a<object data=x>fallback</object>b", "ab"),
            ("a<input value=x>b", "ab"),
            ("a<link rel=stylesheet href=x>b", "ab"),
            ("a<video src=x>no</video>b", "ab"),
            ("a<template><p>t</p></template>b", "ab"),
            ("a<SCRIPT >x</SCRIPT>b", "ab"),
        ] {
            let r = clean(src);
            assert_eq!(r.html, left, "{src}");
            assert!(r.report.elements >= 1, "{src}");
        }
    }

    #[test]
    fn unknown_elements_lose_their_tag_but_keep_their_text() {
        let r = clean("<center>Hi <font color=red>there</font></center>");
        assert_eq!(r.html, "Hi there");
        assert_eq!(r.report.elements, 2);
    }

    #[test]
    fn disallowed_attributes_are_removed_and_counted() {
        let r = clean(
            "<p class=\"x\" onclick=\"evil()\" data-a=1 id=\"ok\" lang=\"en-CA\" dir=\"RTL\">x</p><img src=a.png srcset=\"b.png 2x\" onerror=x>",
        );
        assert_eq!(
            r.html,
            "<p id=\"ok\" lang=\"en-CA\" dir=\"rtl\">x</p><img src=\"a.png\"/>"
        );
        assert_eq!(r.report.attributes, 5);
        let r = clean("<div colspan=2 href=\"#a\" src=\"a.png\" start=3>x</div>");
        assert_eq!(r.html, "<div>x</div>");
        assert_eq!(r.report.attributes, 4);
        let r =
            clean("<table><tr><td colspan=\"2\" rowspan=\"x\" scope=\"col\">c</td></tr></table>");
        assert_eq!(
            r.html,
            "<table><tr><td colspan=\"2\" scope=\"col\">c</td></tr></table>"
        );
        assert_eq!(r.report.attributes, 1);
        let r = clean(
            "<ol start=\"5\" reversed><li>a</li></ol><details open><summary>s</summary>t</details>",
        );
        assert_eq!(
            r.html,
            "<ol start=\"5\" reversed=\"\"><li>a</li></ol><details open=\"\"><summary>s</summary>t</details>"
        );
    }

    #[test]
    fn dangerous_urls_are_removed_never_repaired() {
        for href in [
            "javascript:alert(1)",
            "JAVASCRIPT:alert(1)",
            "java&#x09;script:alert(1)",
            "&#106;avascript:alert(1)",
            "javascript&colon;alert(1)",
            "data:text/html;base64,PHNjcmlwdD4=",
            "vbscript:x",
            "file:///etc/passwd",
            "//evil.example",
        ] {
            let r = clean(&format!("<a href=\"{href}\">x</a>"));
            assert_eq!(r.html, "<a>x</a>", "{href}");
            assert_eq!(r.report.urls, 1, "{href}");
        }
        let r = clean(
            "<a href=\"https://example.com/a?b=1&amp;c=2\">x</a><a href=\"mailto:a@b.co\">m</a><a href=\"Notes/Plan.md\">n</a>",
        );
        assert_eq!(r.report.urls, 0);
        assert!(r.html.contains("https://example.com/a?b=1&amp;c=2"));
        let r = clean(
            "<img src=\"https://example.com/pixel.gif\"><img src=\"//example.com/p.gif\"><img src=\"file:///x.png\">",
        );
        assert_eq!(r.html, "<img/><img/><img/>");
        assert_eq!(r.report.urls, 3);
    }

    #[test]
    fn style_declarations_are_filtered_and_counted() {
        let r = clean(
            "<p style=\"color: red; position: fixed; background: url(x); width: calc(1px+1px)\">x</p>",
        );
        assert_eq!(r.html, "<p style=\"color:red\">x</p>");
        assert_eq!(r.report.properties, 3);
        let r = clean("<p style=\"position:fixed\">x</p>");
        assert_eq!(r.html, "<p>x</p>");
        assert_eq!(r.report.total(), 1);
    }

    #[test]
    fn implied_end_tags_keep_lists_tables_and_paragraphs_flat() {
        let r = clean(
            "<ul><li>a<li>b<li>c</ul><table><tr><td>1<td>2<tr><td>3</table><p>one<p>two<div>d</div>",
        );
        assert_eq!(
            r.html,
            "<ul><li>a</li><li>b</li><li>c</li></ul><table><tr><td>1</td><td>2</td></tr><tr><td>3</td></tr></table><p>one</p><p>two</p><div>d</div>"
        );
    }

    #[test]
    fn unmatched_and_misnested_end_tags_never_repair_into_anything_else() {
        assert_eq!(clean("a</p>b</div>c").html, "abc");
        assert_eq!(clean("<b><i>x</b>y</i>").html, "<b><i>x</i></b>y");
        assert_eq!(clean("<p>open").html, "<p>open</p>");
    }

    #[test]
    fn comments_and_conditional_tricks_vanish() {
        assert_eq!(clean("a<!-- <script>x</script> -->b").html, "ab");
        assert_eq!(
            clean("<!--[if IE]><script>x</script><![endif]-->ok").html,
            "ok"
        );
        assert_eq!(
            clean("<p/>x").html,
            "<p>x</p>",
            "HTML ignores the slash of a non-void tag"
        );
    }

    #[test]
    fn limits_are_errors_that_draw_nothing() {
        assert_eq!(
            sanitize_html(&"a".repeat(64 * 1024 + 1))
                .unwrap_err()
                .message,
            "the block is larger than 64 KB"
        );
        assert!(sanitize_html(&"a".repeat(64 * 1024)).is_ok());
        let deep = "<div>".repeat(33);
        assert_eq!(
            sanitize_html(&deep).unwrap_err().message,
            "nesting is deeper than 32 levels"
        );
        assert!(sanitize_html(&"<div>".repeat(32)).is_ok());
        let many = "<b></b>".repeat(2001);
        assert_eq!(
            sanitize_html(&many).unwrap_err().message,
            "the block has more than 2,000 elements"
        );
        assert!(sanitize_html(&"<b></b>".repeat(2000)).is_ok());
    }

    #[test]
    fn output_is_idempotent_and_verifies() {
        let src = "<DIV style='COLOR:red;x:y' onclick=1><p>a<p>b &lt;i&gt; <a href=' https://x.example/ '>l</a><img src=\"data:image/png;base64,iVBORw0KGgoBAgM=\"></DIV><script>1</script>";
        let once = clean(src);
        assert_eq!(verify_output(&once.html), Ok(()));
        let twice = clean(&once.html);
        assert_eq!(once.html, twice.html);
        assert!(twice.report.is_clean());
    }

    #[test]
    fn the_verifier_rejects_what_the_sanitizer_never_writes() {
        for bad in [
            "<script>x</script>",
            "<p onclick=\"x\">a</p>",
            "<a href=\"javascript:x\">a</a>",
            "<p style=\"position:fixed\">a</p>",
            "<img src=\"http://x/a.png\"/>",
            "<p>unclosed",
            "</p>",
            "<div class=\"x\">a</div>",
            "<center>a</center>",
        ] {
            assert!(verify_output(bad).is_err(), "{bad}");
        }
        for bad in [
            format!("<p title=\"{}\">x</p>", "x".repeat(1001)),
            "<td colspan=\"1001\">x</td>".to_string(),
            "<td scope=\"evil\">x</td>".to_string(),
            "<img alt=\"x\" width=\"10evil\"/>".to_string(),
            "<details open=\"false\">x</details>".to_string(),
        ] {
            assert!(verify_output(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn hostile_input_never_panics_and_always_verifies() {
        let pieces = [
            "<",
            ">",
            "</",
            "<p",
            "<a href=",
            "<img src=",
            "style=\"",
            "color:red",
            ";",
            "\"",
            "'",
            "=",
            "&",
            "&#",
            "<script>",
            "</script>",
            "<!--",
            "-->",
            "javascript:",
            "data:image/png;base64,",
            " ",
            "é",
            "<div>",
            "</div>",
            "<li>",
            "<td>",
            "<table>",
            "onclick=",
            "x",
            "<svg>",
            "</svg>",
            "<b>",
            "</b>",
            "url(",
            "http://x.example/",
            "\u{0}",
        ];
        let mut state: u64 = 0xA5A5_5A5A_1234_4321;
        for _ in 0..3000 {
            let mut s = String::new();
            for _ in 0..(state % 40 + 1) {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                s.push_str(pieces[(state % pieces.len() as u64) as usize]);
            }
            if let Ok(r) = sanitize_html(&s) {
                assert_eq!(verify_output(&r.html), Ok(()), "{s:?} gave {:?}", r.html);
            }
        }
    }
}
