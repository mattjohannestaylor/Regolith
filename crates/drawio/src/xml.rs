//! An ordered XML tree that keeps unknown elements, attributes, comments and processing
//! instructions for byte-faithful round trips.
//!
//! The parser rejects `DOCTYPE`/entity declarations (no entity expansion), malformed tags,
//! invalid UTF-8 and oversized or over-deep input. Element spans record the byte range in the
//! decoded source so an untouched `<diagram>` can be emitted verbatim.
//!
//! licence: AGPL-3.0-or-later (D102, D369).

use std::ops::Range;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::error::{DrawioError, Result};
use crate::limits::{MAX_ATTR_VALUE_BYTES, MAX_ATTRS_PER_ELEMENT, MAX_XML_DEPTH};

/// A parsed XML document with its prolog, root element and trailing nodes.
#[derive(Clone, Debug, PartialEq)]
pub struct XmlDocument {
    pub bom: bool,
    /// Nodes before the root element: XML declaration, comments, PIs and whitespace.
    pub prolog: Vec<XmlNode>,
    pub root: XmlElement,
    /// Whitespace/comments/PIs after the root element.
    pub trailing: Vec<XmlNode>,
}

/// One element of the ordered tree.
#[derive(Clone, Debug, PartialEq)]
pub struct XmlElement {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<XmlNode>,
    /// Byte range in the source string passed to the parser.
    pub span: Option<Range<usize>>,
    pub self_closing: bool,
}

/// Any node that can occur inside an XML element.
#[derive(Clone, Debug, PartialEq)]
pub enum XmlNode {
    Element(XmlElement),
    Text(String),
    CData(String),
    Comment(String),
    Pi(String),
    Decl(String),
}

impl XmlElement {
    /// A new element with the given name and no attributes or children.
    pub fn new(name: impl Into<String>) -> Self {
        XmlElement {
            name: name.into(),
            attrs: Vec::new(),
            children: Vec::new(),
            span: None,
            self_closing: false,
        }
    }

    /// Value of the first attribute named `name`.
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// Set `name` in place when present, otherwise append it.
    pub fn set_attr(&mut self, name: impl Into<String>, value: impl Into<String>) {
        let name = name.into();
        let value = value.into();
        if let Some((_, current)) = self.attrs.iter_mut().find(|(k, _)| k == &name) {
            *current = value;
        } else {
            self.attrs.push((name, value));
        }
    }

    /// Remove the first attribute named `name`.
    pub fn remove_attr(&mut self, name: &str) -> Option<String> {
        let at = self.attrs.iter().position(|(k, _)| k == name)?;
        Some(self.attrs.remove(at).1)
    }

    pub fn has_attr(&self, name: &str) -> bool {
        self.attrs.iter().any(|(k, _)| k == name)
    }

    /// Parse an attribute as a finite number with the draw.io safety guard.
    pub fn attr_f64(&self, name: &str) -> Option<f64> {
        self.attr(name).and_then(parse_number)
    }

    /// True when the attribute is present and equals `1` or `true`.
    pub fn attr_is_true(&self, name: &str) -> bool {
        matches!(self.attr(name), Some("1" | "true"))
    }

    /// Iterate the child elements with their index.
    pub fn elements(&self) -> impl Iterator<Item = (usize, &XmlElement)> {
        self.children
            .iter()
            .enumerate()
            .filter_map(|(i, n)| match n {
                XmlNode::Element(e) => Some((i, e)),
                _ => None,
            })
    }

    pub fn child(&self, name: &str) -> Option<&XmlElement> {
        self.elements()
            .find(|(_, e)| e.name == name)
            .map(|(_, e)| e)
    }

    pub fn child_mut(&mut self, name: &str) -> Option<&mut XmlElement> {
        self.children.iter_mut().find_map(|n| match n {
            XmlNode::Element(e) if e.name == name => Some(e),
            _ => None,
        })
    }

    /// The concatenated text/CDATA content of this element's direct children.
    pub fn text_content(&self) -> String {
        let mut out = String::new();
        for child in &self.children {
            match child {
                XmlNode::Text(t) | XmlNode::CData(t) => out.push_str(t),
                _ => {}
            }
        }
        out
    }

    /// Append a child, merging adjacent text nodes so parsing and building produce a tidy tree.
    pub fn push(&mut self, node: XmlNode) {
        match node {
            XmlNode::Text(text) => {
                if let Some(XmlNode::Text(last)) = self.children.last_mut() {
                    last.push_str(&text);
                } else {
                    self.children.push(XmlNode::Text(text));
                }
            }
            other => self.children.push(other),
        }
    }

    /// Serialize this element and its children.
    pub fn write_to(&self, out: &mut String) {
        out.push('<');
        out.push_str(&self.name);
        for (key, value) in &self.attrs {
            out.push(' ');
            out.push_str(key);
            out.push_str("=\"");
            out.push_str(&escape_attr(value));
            out.push('"');
        }
        if self.children.is_empty() {
            if self.self_closing || self.name == "mxGeometry" {
                out.push_str("/>");
            } else {
                out.push_str("></");
                out.push_str(&self.name);
                out.push('>');
            }
        } else {
            out.push('>');
            for child in &self.children {
                child.write_to(out);
            }
            out.push_str("</");
            out.push_str(&self.name);
            out.push('>');
        }
    }

    /// Serialize this element as a standalone string.
    pub fn to_xml(&self) -> String {
        let mut out = String::new();
        self.write_to(&mut out);
        out
    }
}

impl XmlNode {
    pub fn write_to(&self, out: &mut String) {
        match self {
            XmlNode::Element(e) => e.write_to(out),
            XmlNode::Text(t) => out.push_str(&escape_text(t)),
            XmlNode::CData(t) => {
                out.push_str("<![CDATA[");
                out.push_str(t);
                out.push_str("]]>");
            }
            XmlNode::Comment(t) => {
                out.push_str("<!--");
                out.push_str(t);
                out.push_str("-->");
            }
            XmlNode::Pi(t) => {
                out.push_str("<?");
                out.push_str(t);
                out.push_str("?>");
            }
            XmlNode::Decl(t) => {
                out.push_str("<?");
                out.push_str(t);
                out.push_str("?>");
            }
        }
    }
}

impl XmlDocument {
    /// Serialize the whole document, including an optional BOM and the prolog.
    pub fn to_xml(&self) -> String {
        let mut out = String::new();
        if self.bom {
            out.push('\u{feff}');
        }
        for node in &self.prolog {
            node.write_to(&mut out);
        }
        self.root.write_to(&mut out);
        for node in &self.trailing {
            node.write_to(&mut out);
        }
        out
    }
}

/// Escape text for an XML text node.
pub fn escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(c),
        }
    }
    out
}

/// Escape a value for an XML attribute in double quotes.
pub fn escape_attr(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

/// Parse a draw.io number with the safety guard: finite and `|n| < 1e7`.
pub fn parse_number(text: &str) -> Option<f64> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && n.abs() < 1e7)
}

/// Parse an XML string (without BOM handling; the caller strips and records the BOM).
pub fn parse_xml(source: &str) -> Result<XmlDocument> {
    parse_xml_with_bom(source, false)
}

/// Parse decoded UTF-8 text and remember whether a BOM should be written back.
pub fn parse_xml_with_bom(source: &str, bom: bool) -> Result<XmlDocument> {
    let mut reader = Reader::from_str(source);
    reader.config_mut().check_end_names = true;
    reader.config_mut().check_comments = true;
    let mut stack: Vec<Frame> = Vec::new();
    let mut prolog: Vec<XmlNode> = Vec::new();
    let mut root: Option<XmlElement> = None;
    let mut trailing: Vec<XmlNode> = Vec::new();
    let mut buf = Vec::new();

    loop {
        let start = reader.buffer_position() as usize;
        let event = reader
            .read_event_into(&mut buf)
            .map_err(|e| DrawioError::Xml(e.to_string()))?;
        let end = reader.buffer_position() as usize;
        match event {
            Event::Start(e) => {
                if stack.len() + 1 > MAX_XML_DEPTH {
                    return Err(DrawioError::Limit(format!(
                        "more than {MAX_XML_DEPTH} nested XML elements"
                    )));
                }
                let mut element = build_element(&e, &reader, start..end)?;
                element.self_closing = false;
                stack.push(Frame { element, start });
            }
            Event::Empty(e) => {
                if stack.len() + 1 > MAX_XML_DEPTH {
                    return Err(DrawioError::Limit(format!(
                        "more than {MAX_XML_DEPTH} nested XML elements"
                    )));
                }
                let mut element = build_element(&e, &reader, start..end)?;
                element.self_closing = true;
                place_node(
                    XmlNode::Element(element),
                    &mut stack,
                    &mut prolog,
                    &mut root,
                    &mut trailing,
                )?;
            }
            Event::End(e) => {
                let frame = stack
                    .pop()
                    .ok_or_else(|| DrawioError::Xml("unexpected closing tag".to_string()))?;
                if e.name().as_ref() != frame.element.name.as_bytes() {
                    let closing = String::from_utf8_lossy(e.name().as_ref()).into_owned();
                    return Err(DrawioError::Xml(format!(
                        "mismatched closing tag </{closing}> for <{}>",
                        frame.element.name
                    )));
                }
                let mut element = frame.element;
                element.span = Some(frame.start..end);
                place_node(
                    XmlNode::Element(element),
                    &mut stack,
                    &mut prolog,
                    &mut root,
                    &mut trailing,
                )?;
            }
            Event::Text(e) => {
                let text = e
                    .decode()
                    .map_err(|err| DrawioError::Encoding(err.to_string()))?
                    .into_owned();
                push_text(&text, &mut stack, &mut prolog, &mut root, &mut trailing)?;
            }
            Event::CData(e) => {
                let text = String::from_utf8(e.into_inner().into_owned())
                    .map_err(|err| DrawioError::Encoding(err.to_string()))?;
                let node = XmlNode::CData(text);
                place_node(node, &mut stack, &mut prolog, &mut root, &mut trailing)?;
            }
            Event::Comment(e) => {
                let text = e
                    .decode()
                    .map_err(|err| DrawioError::Encoding(err.to_string()))?
                    .into_owned();
                place_node(
                    XmlNode::Comment(text),
                    &mut stack,
                    &mut prolog,
                    &mut root,
                    &mut trailing,
                )?;
            }
            Event::PI(e) => {
                let text = String::from_utf8(e.into_inner().into_owned())
                    .map_err(|err| DrawioError::Encoding(err.to_string()))?;
                place_node(
                    XmlNode::Pi(text),
                    &mut stack,
                    &mut prolog,
                    &mut root,
                    &mut trailing,
                )?;
            }
            Event::Decl(e) => {
                let text = String::from_utf8(e.to_vec())
                    .map_err(|err| DrawioError::Encoding(err.to_string()))?;
                place_node(
                    XmlNode::Decl(text),
                    &mut stack,
                    &mut prolog,
                    &mut root,
                    &mut trailing,
                )?;
            }
            Event::DocType(_) => {
                return Err(DrawioError::Xml(
                    "DOCTYPE and entity declarations are not accepted".to_string(),
                ));
            }
            Event::GeneralRef(e) => {
                let resolved = resolve_reference(&e)?;
                push_text(&resolved, &mut stack, &mut prolog, &mut root, &mut trailing)?;
            }
            Event::Eof => break,
        }
        buf.clear();
    }

    if !stack.is_empty() {
        return Err(DrawioError::Xml("unclosed element".to_string()));
    }
    let root = root.ok_or_else(|| DrawioError::Xml("no root element".to_string()))?;
    Ok(XmlDocument {
        bom,
        prolog,
        root,
        trailing,
    })
}

struct Frame {
    element: XmlElement,
    start: usize,
}

fn build_element(
    e: &BytesStart<'_>,
    reader: &Reader<&[u8]>,
    span: Range<usize>,
) -> Result<XmlElement> {
    let name = std::str::from_utf8(e.name().as_ref())
        .map_err(|err| DrawioError::Xml(err.to_string()))?
        .to_string();
    let mut attrs: Vec<(String, String)> = Vec::new();
    for attribute in e.attributes() {
        let attribute = attribute.map_err(|err| DrawioError::Xml(err.to_string()))?;
        if attrs.len() >= MAX_ATTRS_PER_ELEMENT {
            return Err(DrawioError::Limit(format!(
                "more than {MAX_ATTRS_PER_ELEMENT} attributes on <{name}>"
            )));
        }
        let key = std::str::from_utf8(attribute.key.as_ref())
            .map_err(|err| DrawioError::Xml(err.to_string()))?
            .to_string();
        if attrs.iter().any(|(existing, _)| existing == &key) {
            return Err(DrawioError::Xml(format!(
                "duplicate attribute {key} on <{name}>"
            )));
        }
        let value = attribute
            .decoded_and_normalized_value(quick_xml::XmlVersion::Implicit1_0, reader.decoder())
            .map_err(|err| DrawioError::Xml(err.to_string()))?
            .into_owned();
        if value.len() > MAX_ATTR_VALUE_BYTES {
            return Err(DrawioError::Limit(format!(
                "attribute {key} is larger than {MAX_ATTR_VALUE_BYTES} bytes"
            )));
        }
        attrs.push((key, value));
    }
    Ok(XmlElement {
        name,
        attrs,
        children: Vec::new(),
        span: Some(span),
        self_closing: false,
    })
}

fn resolve_reference(reference: &quick_xml::events::BytesRef<'_>) -> Result<String> {
    if let Some(ch) = reference
        .resolve_char_ref()
        .map_err(|e| DrawioError::Xml(e.to_string()))?
    {
        return Ok(ch.to_string());
    }
    let name = reference
        .decode()
        .map_err(|e| DrawioError::Encoding(e.to_string()))?;
    Ok(match name.as_ref() {
        "amp" => "&".to_string(),
        "lt" => "<".to_string(),
        "gt" => ">".to_string(),
        "quot" => "\"".to_string(),
        "apos" => "'".to_string(),
        other => {
            return Err(DrawioError::Xml(format!(
                "unknown or declared entity &{other};"
            )));
        }
    })
}

fn place_node(
    node: XmlNode,
    stack: &mut [Frame],
    prolog: &mut Vec<XmlNode>,
    root: &mut Option<XmlElement>,
    trailing: &mut Vec<XmlNode>,
) -> Result<()> {
    if let Some(frame) = stack.last_mut() {
        frame.element.push(node);
        return Ok(());
    }
    match node {
        XmlNode::Element(e) => {
            if root.is_some() {
                return Err(DrawioError::Xml("more than one root element".to_string()));
            }
            *root = Some(e);
        }
        other => {
            if root.is_some() {
                trailing.push(other);
            } else {
                prolog.push(other);
            }
        }
    }
    Ok(())
}

fn push_text(
    text: &str,
    stack: &mut [Frame],
    prolog: &mut Vec<XmlNode>,
    root: &mut Option<XmlElement>,
    trailing: &mut Vec<XmlNode>,
) -> Result<()> {
    if text.is_empty() {
        return Ok(());
    }
    if let Some(frame) = stack.last_mut() {
        frame.element.push(XmlNode::Text(text.to_string()));
        return Ok(());
    }
    let target = if root.is_some() { trailing } else { prolog };
    match target.last_mut() {
        Some(XmlNode::Text(last)) => last.push_str(text),
        _ => target.push(XmlNode::Text(text.to_string())),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_attributes_order_comments_and_entities() {
        let source = "<?xml version=\"1.0\"?>\n<!-- c --><a z=\"1\" a=\"&lt;&amp;&gt;\">x &amp; y<!-- keep --><b/></a>\n";
        let doc = parse_xml_with_bom(source, false).expect("parses");
        assert_eq!(doc.root.name, "a");
        assert_eq!(doc.root.attrs[0].0, "z");
        assert_eq!(doc.root.attrs[1].1, "<&>");
        let back = doc.to_xml();
        let again = parse_xml_with_bom(&back, false).expect("reparses");
        assert_eq!(doc, again);
        assert!(back.contains("<!-- keep -->"));
    }

    #[test]
    fn rejects_doctype_duplicate_attributes_and_unknown_entities() {
        for bad in [
            "<!DOCTYPE x [<!ENTITY a \"b\">]><a/>",
            "<a x=\"1\" x=\"2\"/>",
            "<a>&unknown;</a>",
            "<a><b></a>",
        ] {
            assert!(parse_xml_with_bom(bad, false).is_err(), "{bad}");
        }
    }

    #[test]
    fn records_spans_for_top_level_children() {
        let source = "<r><d id=\"a\">x</d><d id=\"b\"><c/></d></r>";
        let doc = parse_xml_with_bom(source, false).expect("parses");
        let first = doc.root.child("d").unwrap();
        let range = first.span.clone().unwrap();
        assert_eq!(&source[range], "<d id=\"a\">x</d>");
        let second = doc.root.elements().nth(1).unwrap().1;
        let range = second.span.clone().unwrap();
        assert_eq!(&source[range], "<d id=\"b\"><c/></d>");
    }

    #[test]
    fn depth_limit_is_enforced() {
        let deep = format!(
            "{}{}",
            "<a>".repeat(MAX_XML_DEPTH + 1),
            "</a>".repeat(MAX_XML_DEPTH + 1)
        );
        assert!(matches!(parse_xml(&deep), Err(DrawioError::Limit(_))));
    }
}
