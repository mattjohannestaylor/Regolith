//! The draw.io document model backed by an ordered XML tree.
//!
//! Every known field is read from and written back into the DOM node that holds it, so unknown
//! attributes, wrapper properties, geometry children, comments, processing instructions, `<defs>`
//! and raw style strings survive an edit untouched.
//!
//! licence: AGPL-3.0-or-later (D102, D369).

use std::ops::Range;

use crate::codec;
use crate::error::{DrawioError, Result};
use crate::limits::{
    MAX_CELLS_PER_PAGE, MAX_DEPTH, MAX_FILE_BYTES, MAX_LABEL_BYTES, MAX_PAGES, MAX_TOTAL_CELLS,
    MAX_TOTAL_DECOMPRESSED_BYTES, MAX_WAYPOINTS,
};
use crate::style::StyleString;
use crate::xml::{self, XmlDocument, XmlElement, XmlNode};

/// The form of a draw.io file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    /// `<mxfile>` with one or more `<diagram>` pages.
    MxFile,
    /// A bare `<mxGraphModel>` root.
    BareGraphModel,
    /// An SVG whose root carries a draw.io `content` attribute.
    EmbeddedSvg,
}

impl FileKind {
    pub fn label(self) -> &'static str {
        match self {
            FileKind::MxFile => "mxfile",
            FileKind::BareGraphModel => "mxGraphModel",
            FileKind::EmbeddedSvg => "draw.io SVG",
        }
    }
}

/// Whether a page stores its graph inline or compressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageForm {
    Plain,
    Compressed,
}

/// A point in page coordinates.
pub type Point = (f64, f64);

/// A rectangle in page coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Rect {
            x,
            y,
            width: width.max(0.0),
            height: height.max(0.0),
        }
    }

    pub fn right(&self) -> f64 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.height
    }

    pub fn centre(&self) -> Point {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    pub fn contains(&self, point: Point) -> bool {
        point.0 >= self.x
            && point.0 <= self.right()
            && point.1 >= self.y
            && point.1 <= self.bottom()
    }

    pub fn intersects(&self, other: &Rect) -> bool {
        self.x <= other.right()
            && other.x <= self.right()
            && self.y <= other.bottom()
            && other.y <= self.bottom()
    }

    pub fn union(&self, other: &Rect) -> Rect {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        let right = self.right().max(other.right());
        let bottom = self.bottom().max(other.bottom());
        Rect {
            x,
            y,
            width: right - x,
            height: bottom - y,
        }
    }
}

/// Parsed geometry of one cell; the DOM node remains authoritative for unknown fields.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Geometry {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub relative: bool,
    pub source_point: Option<Point>,
    pub target_point: Option<Point>,
    pub waypoints: Vec<Point>,
    pub offset: Option<Point>,
    pub alternate_bounds: Option<Rect>,
}

/// A `<mxCell>`, possibly wrapped in a `<UserObject>` or `<object>` carrying metadata.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub element: XmlElement,
}

/// One entry under `<root>`: an editable cell or any node we keep verbatim.
#[derive(Clone, Debug, PartialEq)]
pub enum RootNode {
    Cell(Cell),
    Unknown(XmlNode),
}

/// A parsed `<mxGraphModel>` with its `<root>` nodes and every unknown sibling preserved.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphModel {
    pub element: XmlElement,
    pub nodes: Vec<RootNode>,
    pub(crate) root_child_index: Option<usize>,
}

/// One `<diagram>` page.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawioPage {
    pub element: XmlElement,
    pub graph: Option<GraphModel>,
    pub form: PageForm,
    pub dirty: bool,
    pub raw_span: Option<Range<usize>>,
    pub root_child_index: Option<usize>,
}

/// Extra state for an SVG carrying an embedded draw.io document.
#[derive(Clone, Debug, PartialEq)]
pub struct EmbeddedSvg {
    pub source: String,
    pub inner_raw: String,
    pub inner_kind: FileKind,
    pub inner_prolog: Vec<XmlNode>,
    pub inner_root: XmlElement,
    pub inner_bom: bool,
}

/// A parsed draw.io document, editable and serializable back to its original form.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawioDocument {
    pub kind: FileKind,
    pub bom: bool,
    pub prolog: Vec<XmlNode>,
    /// Outer root (`<mxfile>`, `<mxGraphModel>` or `<svg>`).
    pub root: XmlElement,
    pub pages: Vec<DrawioPage>,
    pub raw: String,
    pub embedded: Option<EmbeddedSvg>,
    pub revision: u64,
    structural_dirty: bool,
}

impl Cell {
    pub fn new(id: &str, parent: &str) -> Self {
        let mut element = XmlElement::new("mxCell");
        if !id.is_empty() {
            element.set_attr("id", id);
        }
        if !parent.is_empty() {
            element.set_attr("parent", parent);
        }
        Cell { element }
    }

    /// Construct a wrapper cell (`UserObject` or `object`) with an inner `<mxCell>`.
    pub fn new_wrapped(tag: &str, id: &str, label: &str, parent: &str) -> Self {
        let mut wrapper = XmlElement::new(tag);
        wrapper.set_attr("label", label);
        wrapper.set_attr("id", id);
        let cell = Cell::new("", parent);
        wrapper.push(XmlNode::Element(cell.element));
        Cell { element: wrapper }
    }

    pub fn is_wrapper(&self) -> bool {
        matches!(self.element.name.as_str(), "UserObject" | "object")
    }

    pub fn inner(&self) -> Option<&XmlElement> {
        if self.is_wrapper() {
            self.element.child("mxCell")
        } else {
            Some(&self.element)
        }
    }

    pub fn inner_mut(&mut self) -> &mut XmlElement {
        if self.is_wrapper() {
            let has = self.element.child("mxCell").is_some();
            if !has {
                let cell = XmlElement::new("mxCell");
                self.element.push(XmlNode::Element(cell));
            }
            self.element
                .child_mut("mxCell")
                .expect("mxCell was just added")
        } else {
            &mut self.element
        }
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.inner().and_then(|e| e.attr(name))
    }

    pub fn set_attr(&mut self, name: &str, value: impl Into<String>) {
        self.inner_mut().set_attr(name, value);
    }

    pub fn remove_attr(&mut self, name: &str) -> Option<String> {
        self.inner_mut().remove_attr(name)
    }

    pub fn wrapper_attr(&self, name: &str) -> Option<&str> {
        if self.is_wrapper() {
            self.element.attr(name)
        } else {
            None
        }
    }

    pub fn set_wrapper_attr(&mut self, name: &str, value: impl Into<String>) {
        if self.is_wrapper() {
            self.element.set_attr(name, value);
        } else {
            self.set_attr(name, value);
        }
    }

    pub fn id(&self) -> &str {
        self.wrapper_attr("id")
            .or_else(|| self.attr("id"))
            .unwrap_or("")
    }

    pub fn set_id(&mut self, id: &str) {
        if self.is_wrapper() && self.element.has_attr("id") {
            self.element.set_attr("id", id);
        } else {
            self.set_attr("id", id);
        }
    }

    pub fn parent(&self) -> &str {
        self.attr("parent").unwrap_or("")
    }

    pub fn set_parent(&mut self, parent: &str) {
        self.set_attr("parent", parent);
    }

    /// Stored cell text: a wrapper's `label` or the cell's `value`.
    pub fn value(&self) -> &str {
        if self.is_wrapper() {
            self.wrapper_attr("label").unwrap_or("")
        } else {
            self.attr("value").unwrap_or("")
        }
    }

    pub fn set_value(&mut self, value: &str) {
        if value.len() > MAX_LABEL_BYTES {
            return;
        }
        if self.is_wrapper() {
            self.element.set_attr("label", value);
        } else {
            self.set_attr("value", value);
        }
    }

    pub fn style_raw(&self) -> &str {
        self.attr("style").unwrap_or("")
    }

    pub fn style(&self) -> StyleString {
        StyleString::parse(self.style_raw())
    }

    pub fn set_style(&mut self, style: &StyleString) {
        self.set_attr("style", style.raw().to_string());
    }

    pub fn set_style_raw(&mut self, raw: &str) {
        self.set_attr("style", raw.to_string());
    }

    pub fn is_vertex(&self) -> bool {
        matches!(self.attr("vertex"), Some("1" | "true"))
    }

    pub fn set_vertex(&mut self, vertex: bool) {
        if vertex {
            self.set_attr("vertex", "1");
        } else {
            self.remove_attr("vertex");
        }
    }

    pub fn is_edge(&self) -> bool {
        matches!(self.attr("edge"), Some("1" | "true"))
    }

    pub fn set_edge(&mut self, edge: bool) {
        if edge {
            self.set_attr("edge", "1");
        } else {
            self.remove_attr("edge");
        }
    }

    pub fn source(&self) -> Option<&str> {
        self.attr("source")
    }

    pub fn target(&self) -> Option<&str> {
        self.attr("target")
    }

    pub fn set_source(&mut self, id: Option<&str>) {
        match id {
            Some(id) if !id.is_empty() => self.set_attr("source", id),
            _ => {
                self.remove_attr("source");
            }
        }
    }

    pub fn set_target(&mut self, id: Option<&str>) {
        match id {
            Some(id) if !id.is_empty() => self.set_attr("target", id),
            _ => {
                self.remove_attr("target");
            }
        }
    }

    pub fn geometry_element(&self) -> Option<&XmlElement> {
        self.inner().and_then(|e| e.child("mxGeometry"))
    }

    pub fn geometry_element_mut(&mut self) -> Option<&mut XmlElement> {
        self.inner_mut().child_mut("mxGeometry")
    }

    pub fn ensure_geometry_mut(&mut self) -> &mut XmlElement {
        let inner = self.inner_mut();
        let has = inner.child("mxGeometry").is_some();
        if !has {
            let mut geometry = XmlElement::new("mxGeometry");
            geometry.set_attr("as", "geometry");
            inner.push(XmlNode::Element(geometry));
        }
        inner
            .child_mut("mxGeometry")
            .expect("mxGeometry was just added")
    }

    /// Parse geometry without changing the DOM.
    pub fn geometry(&self) -> Geometry {
        let Some(g) = self.geometry_element() else {
            return Geometry::default();
        };
        let mut out = Geometry {
            x: g.attr_f64("x").unwrap_or(0.0),
            y: g.attr_f64("y").unwrap_or(0.0),
            width: g.attr_f64("width").unwrap_or(0.0).max(0.0),
            height: g.attr_f64("height").unwrap_or(0.0).max(0.0),
            relative: matches!(g.attr("relative"), Some("1" | "true")),
            ..Geometry::default()
        };
        for (_, child) in g.elements() {
            match child.name.as_str() {
                "mxPoint" => {
                    let point = (
                        child.attr_f64("x").unwrap_or(0.0),
                        child.attr_f64("y").unwrap_or(0.0),
                    );
                    match child.attr("as") {
                        Some("sourcePoint") => out.source_point = Some(point),
                        Some("targetPoint") => out.target_point = Some(point),
                        Some("offset") => out.offset = Some(point),
                        _ => {}
                    }
                }
                "Array" if child.attr("as") == Some("points") => {
                    for (_, p) in child.elements() {
                        if p.name == "mxPoint" && out.waypoints.len() < MAX_WAYPOINTS {
                            out.waypoints.push((
                                p.attr_f64("x").unwrap_or(0.0),
                                p.attr_f64("y").unwrap_or(0.0),
                            ));
                        }
                    }
                }
                "mxRectangle" if child.attr("as") == Some("alternateBounds") => {
                    out.alternate_bounds = Some(Rect {
                        x: child.attr_f64("x").unwrap_or(0.0),
                        y: child.attr_f64("y").unwrap_or(0.0),
                        width: child.attr_f64("width").unwrap_or(0.0).max(0.0),
                        height: child.attr_f64("height").unwrap_or(0.0).max(0.0),
                    });
                }
                _ => {}
            }
        }
        out
    }

    /// Set an `x`/`y` style attribute on the geometry element, creating it when needed.
    pub fn set_geometry_attr(&mut self, name: &str, value: Option<f64>) {
        let g = self.ensure_geometry_mut();
        match value {
            Some(n) => {
                if let Ok(text) = format_number(n) {
                    g.set_attr(name, text);
                }
            }
            None => {
                g.remove_attr(name);
            }
        }
    }

    pub fn set_position(&mut self, x: f64, y: f64) -> Result<()> {
        let g = self.ensure_geometry_mut();
        g.set_attr("x", format_number(x)?);
        g.set_attr("y", format_number(y)?);
        Ok(())
    }

    pub fn set_size(&mut self, width: f64, height: f64) -> Result<()> {
        if !width.is_finite() || !height.is_finite() || width < 0.0 || height < 0.0 {
            return Err(DrawioError::InvalidEdit(
                "width and height must be finite and not negative".to_string(),
            ));
        }
        let g = self.ensure_geometry_mut();
        g.set_attr("width", format_number(width)?);
        g.set_attr("height", format_number(height)?);
        Ok(())
    }

    pub fn set_relative(&mut self, relative: bool) {
        let g = self.ensure_geometry_mut();
        if relative {
            g.set_attr("relative", "1");
        } else {
            g.remove_attr("relative");
        }
    }

    /// Set or clear an `mxPoint` child with the given `as` value (`sourcePoint`, `targetPoint`,
    /// `offset`), keeping unknown children intact.
    pub fn set_geometry_point(&mut self, as_name: &str, point: Option<Point>) -> Result<()> {
        let g = self.ensure_geometry_mut();
        let existing = g
            .children
            .iter()
            .position(|n| matches!(n, XmlNode::Element(e) if e.name == "mxPoint" && e.attr("as") == Some(as_name)));
        match (point, existing) {
            (Some((x, y)), Some(index)) => {
                if let XmlNode::Element(e) = &mut g.children[index] {
                    e.set_attr("x", format_number(x)?);
                    e.set_attr("y", format_number(y)?);
                }
            }
            (Some((x, y)), None) => {
                let mut e = XmlElement::new("mxPoint");
                e.set_attr("x", format_number(x)?);
                e.set_attr("y", format_number(y)?);
                e.set_attr("as", as_name);
                e.self_closing = true;
                g.push(XmlNode::Element(e));
            }
            (None, Some(index)) => {
                g.children.remove(index);
            }
            (None, None) => {}
        }
        Ok(())
    }

    pub fn set_waypoints(&mut self, points: &[Point]) -> Result<()> {
        if points.len() > MAX_WAYPOINTS {
            return Err(DrawioError::Limit(format!(
                "an edge may hold at most {MAX_WAYPOINTS} waypoints"
            )));
        }
        let g = self.ensure_geometry_mut();
        let array_index = g.children.iter().position(
            |n| matches!(n, XmlNode::Element(e) if e.name == "Array" && e.attr("as") == Some("points")),
        );
        if points.is_empty() {
            if let Some(index) = array_index {
                g.children.remove(index);
            }
            return Ok(());
        }
        let mut array = XmlElement::new("Array");
        array.set_attr("as", "points");
        for &(x, y) in points {
            let mut p = XmlElement::new("mxPoint");
            p.set_attr("x", format_number(x)?);
            p.set_attr("y", format_number(y)?);
            p.self_closing = true;
            array.push(XmlNode::Element(p));
        }
        match array_index {
            Some(index) => {
                if let XmlNode::Element(old) = &mut g.children[index] {
                    let mut unknown: Vec<XmlNode> = old
                        .children
                        .iter()
                        .filter(|n| !matches!(n, XmlNode::Element(e) if e.name == "mxPoint"))
                        .cloned()
                        .collect();
                    // Keep unknown Array children after the fresh waypoint list.
                    let mut new_element = array;
                    let mut merged = std::mem::take(&mut new_element.children);
                    merged.append(&mut unknown);
                    new_element.children = merged;
                    g.children[index] = XmlNode::Element(new_element);
                }
            }
            None => g.push(XmlNode::Element(array)),
        }
        Ok(())
    }

    pub fn set_alternate_bounds(&mut self, bounds: Option<Rect>) -> Result<()> {
        let g = self.ensure_geometry_mut();
        let index = g.children.iter().position(
            |n| matches!(n, XmlNode::Element(e) if e.name == "mxRectangle" && e.attr("as") == Some("alternateBounds")),
        );
        match (bounds, index) {
            (Some(r), Some(i)) => {
                if let XmlNode::Element(e) = &mut g.children[i] {
                    e.set_attr("x", format_number(r.x)?);
                    e.set_attr("y", format_number(r.y)?);
                    e.set_attr("width", format_number(r.width.max(0.0))?);
                    e.set_attr("height", format_number(r.height.max(0.0))?);
                }
            }
            (Some(r), None) => {
                let mut e = XmlElement::new("mxRectangle");
                e.set_attr("x", format_number(r.x)?);
                e.set_attr("y", format_number(r.y)?);
                e.set_attr("width", format_number(r.width.max(0.0))?);
                e.set_attr("height", format_number(r.height.max(0.0))?);
                e.set_attr("as", "alternateBounds");
                e.self_closing = true;
                g.push(XmlNode::Element(e));
            }
            (None, Some(i)) => {
                g.children.remove(i);
            }
            (None, None) => {}
        }
        Ok(())
    }
}

impl GraphModel {
    /// Parse an `<mxGraphModel>` element into cells and preserved nodes; validates cell ids.
    pub fn parse(element: XmlElement, total_cells: &mut usize) -> Result<Self> {
        let root_child_index = element
            .children
            .iter()
            .position(|n| matches!(n, XmlNode::Element(e) if e.name == "root"));
        let mut nodes = Vec::new();
        if let Some(index) = root_child_index
            && let XmlNode::Element(root) = &element.children[index]
        {
            let mut ids: Vec<String> = Vec::new();
            let mut page_cells = 0usize;
            for child in &root.children {
                match child {
                    XmlNode::Element(e) if e.name == "mxCell" => {
                        page_cells += 1;
                        if page_cells > MAX_CELLS_PER_PAGE {
                            return Err(DrawioError::Limit(format!(
                                "more than {MAX_CELLS_PER_PAGE} cells on a page"
                            )));
                        }
                        *total_cells += 1;
                        check_cell_count(*total_cells)?;
                        let cell = Cell { element: e.clone() };
                        check_cell_id(&cell, &mut ids)?;
                        nodes.push(RootNode::Cell(cell));
                    }
                    XmlNode::Element(e)
                        if matches!(e.name.as_str(), "UserObject" | "object")
                            && e.child("mxCell").is_some() =>
                    {
                        page_cells += 1;
                        if page_cells > MAX_CELLS_PER_PAGE {
                            return Err(DrawioError::Limit(format!(
                                "more than {MAX_CELLS_PER_PAGE} cells on a page"
                            )));
                        }
                        *total_cells += 1;
                        check_cell_count(*total_cells)?;
                        let cell = Cell { element: e.clone() };
                        check_cell_id(&cell, &mut ids)?;
                        nodes.push(RootNode::Cell(cell));
                    }
                    other => nodes.push(RootNode::Unknown(other.clone())),
                }
            }
        }
        Ok(GraphModel {
            element,
            nodes,
            root_child_index,
        })
    }

    /// The `<defs>` child of the graph model, if the experimental style compression is used.
    pub fn defs(&self) -> Option<&XmlElement> {
        self.element.child("defs")
    }

    pub fn cells(&self) -> impl Iterator<Item = &Cell> {
        self.nodes.iter().filter_map(|node| match node {
            RootNode::Cell(c) => Some(c),
            RootNode::Unknown(_) => None,
        })
    }

    pub fn cell(&self, id: &str) -> Option<&Cell> {
        self.cells().find(|c| !id.is_empty() && c.id() == id)
    }

    pub fn cell_mut(&mut self, id: &str) -> Option<&mut Cell> {
        if id.is_empty() {
            return None;
        }
        self.nodes.iter_mut().find_map(|node| match node {
            RootNode::Cell(c) if c.id() == id => Some(c),
            _ => None,
        })
    }

    /// Add a cell at the end of `<root>`, creating `<root>` when the page had none.
    pub fn push_cell(&mut self, cell: Cell) {
        self.nodes.push(RootNode::Cell(cell));
    }

    /// Insert a cell at a root node index.
    pub fn insert_node(&mut self, index: usize, node: RootNode) {
        let index = index.min(self.nodes.len());
        self.nodes.insert(index, node);
    }

    /// Remove a cell by id and return it.
    pub fn remove_cell(&mut self, id: &str) -> Option<Cell> {
        if id.is_empty() {
            return None;
        }
        let index = self.nodes.iter().position(|node| match node {
            RootNode::Cell(c) => c.id() == id,
            RootNode::Unknown(_) => false,
        })?;
        match self.nodes.remove(index) {
            RootNode::Cell(c) => Some(c),
            RootNode::Unknown(_) => None,
        }
    }

    /// Index of a cell in `self.nodes`.
    pub fn node_position(&self, id: &str) -> Option<usize> {
        if id.is_empty() {
            return None;
        }
        self.nodes.iter().position(|node| match node {
            RootNode::Cell(c) => c.id() == id,
            RootNode::Unknown(_) => false,
        })
    }

    /// The next unused numeric cell id on this page.
    pub fn next_id(&self) -> String {
        let mut max = 1u64;
        for cell in self.cells() {
            if let Ok(n) = cell.id().parse::<u64>() {
                max = max.max(n);
            }
        }
        let mut candidate = max + 1;
        while self.cell(&candidate.to_string()).is_some() {
            candidate += 1;
        }
        candidate.to_string()
    }

    /// Build the `<mxGraphModel>` element with every preserved child and current cells.
    pub fn to_element(&self) -> XmlElement {
        let mut element = self.element.clone();
        let mut root_nodes: Vec<XmlNode> = Vec::new();
        for node in &self.nodes {
            match node {
                RootNode::Cell(c) => root_nodes.push(XmlNode::Element(c.element.clone())),
                RootNode::Unknown(n) => root_nodes.push(n.clone()),
            }
        }
        if let Some(index) = self.root_child_index
            && let Some(XmlNode::Element(root)) = element.children.get_mut(index)
        {
            root.children = root_nodes;
            root.self_closing = root.children.is_empty() && root.self_closing;
            return element;
        }
        let mut root = XmlElement::new("root");
        root.children = root_nodes;
        element.push(XmlNode::Element(root));
        element
    }
}

fn check_cell_count(total: usize) -> Result<()> {
    if total > MAX_TOTAL_CELLS {
        return Err(DrawioError::Limit(format!(
            "more than {MAX_TOTAL_CELLS} cells in the file"
        )));
    }
    Ok(())
}

fn check_cell_id(cell: &Cell, ids: &mut Vec<String>) -> Result<()> {
    let id = cell.id();
    if id.is_empty() {
        return Ok(());
    }
    if ids.iter().any(|existing| existing == id) {
        return Err(DrawioError::Damaged(format!("duplicate cell id {id}")));
    }
    ids.push(id.to_string());
    Ok(())
}

impl DrawioPage {
    pub fn id(&self) -> &str {
        self.element.attr("id").unwrap_or("")
    }

    pub fn set_id(&mut self, id: &str) {
        self.element.set_attr("id", id);
    }

    pub fn name(&self) -> &str {
        self.element.attr("name").unwrap_or("")
    }

    pub fn set_name(&mut self, name: &str) {
        self.element.set_attr("name", name);
    }

    pub fn group(&self) -> Option<&str> {
        self.element.attr("group")
    }

    pub fn alt(&self) -> Option<&str> {
        self.element.attr("alt")
    }

    pub fn view_box(&self) -> Option<&str> {
        self.element.attr("viewBox")
    }

    /// Serialize the `<diagram>` element, updating its graph or compressed body.
    pub fn to_element(&self) -> Result<XmlElement> {
        let mut element = self.element.clone();
        let Some(graph) = &self.graph else {
            return Ok(element);
        };
        let graph_element = graph.to_element();
        match self.form {
            PageForm::Plain => {
                let position = element
                    .children
                    .iter()
                    .position(|n| matches!(n, XmlNode::Element(e) if e.name == "mxGraphModel"));
                match position {
                    Some(i) => element.children[i] = XmlNode::Element(graph_element),
                    None => element.push(XmlNode::Element(graph_element)),
                }
            }
            PageForm::Compressed => {
                let encoded = codec::encode_page(&graph_element.to_xml())?;
                let position = element
                    .children
                    .iter()
                    .position(|n| matches!(n, XmlNode::Text(t) if !t.trim().is_empty()));
                match position {
                    Some(i) => element.children[i] = XmlNode::Text(encoded),
                    None => element.push(XmlNode::Text(encoded)),
                }
            }
        }
        Ok(element)
    }
}

impl DrawioDocument {
    /// Parse a complete draw.io file or embedded draw.io SVG.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(DrawioError::Limit(format!(
                "file is larger than {MAX_FILE_BYTES} bytes"
            )));
        }
        let text = std::str::from_utf8(bytes).map_err(|e| DrawioError::Encoding(e.to_string()))?;
        let (bom, body) = match text.strip_prefix('\u{feff}') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let outer = xml::parse_xml_with_bom(body, bom)?;
        let root_name = outer.root.name.clone();
        match root_name.as_str() {
            "mxfile" => Self::from_inner(FileKind::MxFile, outer, body.to_string(), None),
            "mxGraphModel" => {
                Self::from_inner(FileKind::BareGraphModel, outer, body.to_string(), None)
            }
            "svg" => {
                let content = outer.root.attr("content").ok_or_else(|| {
                    DrawioError::Unsupported(
                        "an SVG without a draw.io content attribute".to_string(),
                    )
                })?;
                let inner_xml = codec::decode_embedded_content(content)?;
                let inner_stripped = inner_xml.strip_prefix('\u{feff}').unwrap_or(&inner_xml);
                let inner_bom = inner_xml.starts_with('\u{feff}');
                let inner_doc = xml::parse_xml_with_bom(inner_stripped, inner_bom)?;
                let inner_kind = match inner_doc.root.name.as_str() {
                    "mxfile" => FileKind::MxFile,
                    "mxGraphModel" => FileKind::BareGraphModel,
                    other => {
                        return Err(DrawioError::Unsupported(format!(
                            "embedded content root is <{other}>, not mxfile or mxGraphModel"
                        )));
                    }
                };
                let inner_raw = inner_stripped.to_string();
                Self::from_embedded(
                    outer,
                    body.to_string(),
                    inner_doc,
                    inner_kind,
                    inner_raw,
                    inner_bom,
                )
            }
            other => Err(DrawioError::Unsupported(format!(
                "root element <{other}> is not mxfile, mxGraphModel or draw.io SVG"
            ))),
        }
    }

    fn from_inner(
        kind: FileKind,
        doc: XmlDocument,
        raw: String,
        embedded: Option<EmbeddedSvg>,
    ) -> Result<Self> {
        let mut total_cells = 0usize;
        let mut total_decompressed = 0usize;
        let pages = if kind == FileKind::MxFile {
            parse_mxfile_pages(&doc.root, &raw, &mut total_cells, &mut total_decompressed)?
        } else {
            let graph = GraphModel::parse(doc.root.clone(), &mut total_cells)?;
            vec![DrawioPage {
                element: XmlElement::new("diagram"),
                graph: Some(graph),
                form: PageForm::Plain,
                dirty: false,
                raw_span: None,
                root_child_index: None,
            }]
        };
        Ok(DrawioDocument {
            kind,
            bom: doc.bom,
            prolog: doc.prolog,
            root: doc.root,
            pages,
            raw,
            embedded,
            revision: 0,
            structural_dirty: false,
        })
    }

    fn from_embedded(
        outer: XmlDocument,
        svg_source: String,
        inner: XmlDocument,
        inner_kind: FileKind,
        inner_raw: String,
        inner_bom: bool,
    ) -> Result<Self> {
        let mut total_cells = 0usize;
        let mut total_decompressed = 0usize;
        let pages = if inner_kind == FileKind::MxFile {
            parse_mxfile_pages(
                &inner.root,
                &inner_raw,
                &mut total_cells,
                &mut total_decompressed,
            )?
        } else {
            let graph = GraphModel::parse(inner.root.clone(), &mut total_cells)?;
            vec![DrawioPage {
                element: XmlElement::new("diagram"),
                graph: Some(graph),
                form: PageForm::Plain,
                dirty: false,
                raw_span: None,
                root_child_index: None,
            }]
        };
        let embedded = EmbeddedSvg {
            source: svg_source,
            inner_raw,
            inner_kind,
            inner_prolog: inner.prolog,
            inner_root: inner.root,
            inner_bom,
        };
        Ok(DrawioDocument {
            kind: FileKind::EmbeddedSvg,
            bom: outer.bom,
            prolog: outer.prolog,
            root: outer.root,
            pages,
            raw: String::new(),
            embedded: Some(embedded),
            revision: 0,
            structural_dirty: false,
        })
    }

    /// True when the bytes look like a draw.io SVG (`<svg>` root carrying `content` that
    /// decodes to draw.io XML).
    pub fn is_drawio_svg(bytes: &[u8]) -> bool {
        let Ok(text) = std::str::from_utf8(bytes) else {
            return false;
        };
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let Ok(doc) = xml::parse_xml(text) else {
            return false;
        };
        if doc.root.name != "svg" {
            return false;
        }
        doc.root
            .attr("content")
            .is_some_and(|c| codec::decode_embedded_content(c).is_ok())
    }

    pub fn page(&self, index: usize) -> Option<&DrawioPage> {
        self.pages.get(index)
    }

    /// Mutable access to a page; marks that page dirty so it is serialized from the model.
    pub fn page_mut(&mut self, index: usize) -> Option<&mut DrawioPage> {
        let page = self.pages.get_mut(index)?;
        page.dirty = true;
        self.revision = self.revision.wrapping_add(1);
        Some(page)
    }

    /// Mark a page dirty explicitly (used after structural page changes).
    pub fn mark_page_dirty(&mut self, index: usize) {
        if let Some(page) = self.pages.get_mut(index) {
            page.dirty = true;
            self.revision = self.revision.wrapping_add(1);
        }
    }

    pub fn mark_structural_dirty(&mut self) {
        self.structural_dirty = true;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn is_dirty(&self) -> bool {
        self.structural_dirty || self.pages.iter().any(|p| p.dirty)
    }

    pub fn kind(&self) -> FileKind {
        self.kind
    }

    /// Serialize the document back to its original format, copying untouched pages byte-exact.
    pub fn serialize(&self) -> Result<String> {
        let mut out = String::new();
        if self.bom {
            out.push('\u{feff}');
        }
        match self.kind {
            FileKind::MxFile => {
                if !self.is_dirty() {
                    out.push_str(&self.raw);
                    return Ok(out);
                }
                for node in &self.prolog {
                    node.write_to(&mut out);
                }
                out.push_str(&serialize_mxfile(&self.root, &self.pages, &self.raw)?);
            }
            FileKind::BareGraphModel => {
                if !self.is_dirty() {
                    out.push_str(&self.raw);
                    return Ok(out);
                }
                for node in &self.prolog {
                    node.write_to(&mut out);
                }
                if let Some(page) = self.pages.first() {
                    if let Some(graph) = &page.graph {
                        graph.to_element().write_to(&mut out);
                    } else {
                        self.root.write_to(&mut out);
                    }
                } else {
                    self.root.write_to(&mut out);
                }
            }
            FileKind::EmbeddedSvg => {
                let Some(embedded) = &self.embedded else {
                    return Err(DrawioError::Unsupported(
                        "embedded SVG state is missing".to_string(),
                    ));
                };
                if !self.is_dirty() {
                    out.push_str(&embedded.source);
                    return Ok(out);
                }
                let inner_xml = match embedded.inner_kind {
                    FileKind::MxFile => {
                        serialize_mxfile(&embedded.inner_root, &self.pages, &embedded.inner_raw)?
                    }
                    _ => {
                        if let Some(page) = self.pages.first() {
                            page.graph
                                .as_ref()
                                .map(|g| g.to_element().to_xml())
                                .unwrap_or_else(|| embedded.inner_root.to_xml())
                        } else {
                            embedded.inner_root.to_xml()
                        }
                    }
                };
                let escaped = codec::encode_embedded_content(&inner_xml);
                match replace_svg_content(&embedded.source, &escaped) {
                    Some(updated) => out.push_str(&updated),
                    None => {
                        let mut root = self.root.clone();
                        root.set_attr("content", escaped);
                        root.write_to(&mut out);
                    }
                }
            }
        }
        if out.len() > MAX_FILE_BYTES * 2 {
            return Err(DrawioError::Limit(
                "serialized document is unreasonably large".to_string(),
            ));
        }
        Ok(out)
    }

    /// A canonical rendering of the parsed content ignoring compression and page byte layout,
    /// used to decide whether an on-disk file is semantically the same document.
    pub fn semantic_fingerprint(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("{:?};", self.kind));
        for (key, value) in &self.root.attrs {
            if self.kind == FileKind::MxFile && key == "pages" {
                continue;
            }
            if key == "content" {
                continue;
            }
            out.push_str(key);
            out.push('=');
            out.push_str(value);
            out.push(';');
        }
        for page in &self.pages {
            for (key, value) in &page.element.attrs {
                out.push_str(key);
                out.push('=');
                out.push_str(value);
                out.push(';');
            }
            if let Some(graph) = &page.graph {
                out.push_str(&graph.to_element().to_xml());
            }
            out.push('\u{1e}');
        }
        out
    }

    /// Semantic equality against a saved snapshot (formatting and compression differences do not
    /// count as edits).
    pub fn semantically_equal(&self, other: &Self) -> bool {
        self.semantic_fingerprint() == other.semantic_fingerprint()
    }

    /// Compute absolute rectangle for a vertex cell following parent origins, guarding cycles.
    pub fn absolute_rect(&self, page: usize, cell_id: &str) -> Option<Rect> {
        let page = self.page(page)?;
        let graph = page.graph.as_ref()?;
        absolute_rect_of(graph, cell_id)
    }
}

fn parse_mxfile_pages(
    root: &XmlElement,
    raw: &str,
    total_cells: &mut usize,
    total_decompressed: &mut usize,
) -> Result<Vec<DrawioPage>> {
    let mut pages = Vec::new();
    for (index, child) in root.elements() {
        if child.name != "diagram" {
            continue;
        }
        if pages.len() >= MAX_PAGES {
            return Err(DrawioError::Limit(format!("more than {MAX_PAGES} pages")));
        }
        let mut page = DrawioPage {
            element: child.clone(),
            graph: None,
            form: PageForm::Plain,
            dirty: false,
            raw_span: child.span.clone(),
            root_child_index: Some(index),
        };
        let plain = child.child("mxGraphModel").cloned();
        if let Some(graph_element) = plain {
            let graph = GraphModel::parse(graph_element, total_cells)?;
            page.graph = Some(graph);
        } else {
            let text = child.text_content();
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                let decoded = codec::decode_page(trimmed)?;
                if decoded.len() > crate::limits::MAX_PAGE_BYTES {
                    return Err(DrawioError::Limit(
                        "a compressed page is larger than the page limit".to_string(),
                    ));
                }
                *total_decompressed += decoded.len();
                if *total_decompressed > MAX_TOTAL_DECOMPRESSED_BYTES {
                    return Err(DrawioError::Limit(format!(
                        "decompressed pages exceed {MAX_TOTAL_DECOMPRESSED_BYTES} bytes"
                    )));
                }
                let graph_doc = xml::parse_xml(&decoded)?;
                if graph_doc.root.name != "mxGraphModel" {
                    return Err(DrawioError::Damaged(format!(
                        "a compressed page root is <{}>, not mxGraphModel",
                        graph_doc.root.name
                    )));
                }
                let graph = GraphModel::parse(graph_doc.root, total_cells)?;
                page.graph = Some(graph);
                page.form = PageForm::Compressed;
            }
        }
        pages.push(page);
    }
    // Page ids must be unique when present; links address pages by id.
    {
        let mut ids: Vec<String> = Vec::new();
        for page in &pages {
            let id = page.id();
            if id.is_empty() {
                continue;
            }
            if ids.iter().any(|existing| existing == id) {
                return Err(DrawioError::Damaged(format!("duplicate page id {id}")));
            }
            ids.push(id.to_string());
        }
    }
    let _ = raw;
    Ok(pages)
}

fn serialize_mxfile(root: &XmlElement, pages: &[DrawioPage], raw_source: &str) -> Result<String> {
    let mut out = String::new();
    out.push('<');
    out.push_str(&root.name);
    let mut attrs = root.attrs.clone();
    let original_diagrams = root.elements().filter(|(_, e)| e.name == "diagram").count();
    if let Some((_, value)) = attrs.iter_mut().find(|(k, _)| k == "pages") {
        *value = pages.len().to_string();
    } else if original_diagrams != pages.len() {
        attrs.push(("pages".to_string(), pages.len().to_string()));
    }
    for (key, value) in &attrs {
        out.push(' ');
        out.push_str(key);
        out.push_str("=\"");
        out.push_str(&xml::escape_attr(value));
        out.push('"');
    }
    if pages.is_empty() && root.children.is_empty() && root.self_closing {
        out.push_str("/>");
        return Ok(out);
    }
    out.push('>');

    let mut emitted: Vec<bool> = vec![false; pages.len()];
    let mut new_after: std::collections::HashMap<usize, Vec<usize>> =
        std::collections::HashMap::new();
    let mut leading_new: Vec<usize> = Vec::new();
    let mut last_original: Option<usize> = None;
    for (i, page) in pages.iter().enumerate() {
        if let Some(child_index) = page.root_child_index {
            last_original = Some(child_index);
        } else if let Some(child_index) = last_original {
            new_after.entry(child_index).or_default().push(i);
        } else {
            leading_new.push(i);
        }
    }
    let mut first_diagram_emitted = false;

    let write_raw_or_model = |page: &DrawioPage, out: &mut String| -> Result<()> {
        if let Some(span) = &page.raw_span
            && !page.dirty
            && let Some(slice) = raw_source.get(span.clone())
        {
            out.push_str(slice);
            return Ok(());
        }
        page.to_element()?.write_to(out);
        Ok(())
    };

    for (child_index, child) in root.children.iter().enumerate() {
        if let XmlNode::Element(e) = child
            && e.name == "diagram"
        {
            if !first_diagram_emitted {
                for &new_index in &leading_new {
                    write_raw_or_model(&pages[new_index], &mut out)?;
                    emitted[new_index] = true;
                }
                first_diagram_emitted = true;
            }
            if let Some(page_index) = pages
                .iter()
                .position(|p| p.root_child_index == Some(child_index))
            {
                write_raw_or_model(&pages[page_index], &mut out)?;
                emitted[page_index] = true;
            }
            // A diagram whose page was deleted is skipped; new pages after it stay.
            if let Some(extra) = new_after.get(&child_index) {
                for &new_index in extra {
                    write_raw_or_model(&pages[new_index], &mut out)?;
                    emitted[new_index] = true;
                }
            }
            continue;
        }
        child.write_to(&mut out);
    }
    for (i, page) in pages.iter().enumerate() {
        if !emitted[i] {
            write_raw_or_model(page, &mut out)?;
        }
    }
    out.push_str("</");
    out.push_str(&root.name);
    out.push('>');
    Ok(out)
}

/// Replace the value of the `content` attribute of the root `<svg>` start tag while leaving the
/// rest of the document byte-exact.
fn replace_svg_content(source: &str, escaped: &str) -> Option<String> {
    let root_at = source.find("<svg")?;
    let bytes = source.as_bytes();
    let mut i = root_at + 4;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'"' || b == b'\'' {
            quote = Some(b);
            i += 1;
            continue;
        }
        if b == b'>' {
            return None;
        }
        if b.is_ascii_whitespace() {
            let after_ws = i + 1;
            let mut j = after_ws;
            while j < bytes.len()
                && (bytes[j].is_ascii_alphanumeric() || matches!(bytes[j], b'_' | b'-' | b':'))
            {
                j += 1;
            }
            let name = &source[after_ws..j];
            let mut k = j;
            while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                k += 1;
            }
            if name == "content" && k < bytes.len() && bytes[k] == b'=' {
                k += 1;
                while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                    k += 1;
                }
                if k >= bytes.len() {
                    return None;
                }
                let q = bytes[k];
                if q != b'"' && q != b'\'' {
                    return None;
                }
                let value_start = k + 1;
                let mut end = value_start;
                while end < bytes.len() && bytes[end] != q {
                    end += 1;
                }
                if end >= bytes.len() {
                    return None;
                }
                let mut out = String::with_capacity(source.len() + escaped.len());
                out.push_str(&source[..value_start]);
                out.push_str(escaped);
                out.push_str(&source[end..]);
                return Some(out);
            }
            i = j.max(i + 1);
            continue;
        }
        i += 1;
    }
    None
}

/// Format a finite edited number canonically: integers without `.0`, otherwise up to six
/// fractional digits with trailing zeros removed.
pub fn format_number(value: f64) -> Result<String> {
    if !value.is_finite() {
        return Err(DrawioError::InvalidEdit(
            "geometry must be finite".to_string(),
        ));
    }
    if value.abs() >= 1e7 {
        return Err(DrawioError::InvalidEdit(
            "geometry is out of the supported range".to_string(),
        ));
    }
    if value == 0.0 {
        return Ok("0".to_string());
    }
    if value.fract() == 0.0 && value.abs() < 9e15 {
        return Ok(format!("{}", value as i64));
    }
    let mut text = format!("{value:.6}");
    while text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    if text == "-0" {
        text = "0".to_string();
    }
    Ok(text)
}

/// Absolute rectangle of a cell resolved through its parent chain.
pub fn absolute_rect_of(graph: &GraphModel, cell_id: &str) -> Option<Rect> {
    let cell = graph.cell(cell_id)?;
    if !cell.is_vertex() && !cell.is_edge() {
        return None;
    }
    let geom = cell.geometry();
    let mut x = geom.x;
    let mut y = geom.y;
    let width = geom.width;
    let height = geom.height;
    let mut parent = cell.parent().to_string();
    for _ in 0..MAX_DEPTH {
        let Some(parent_cell) = graph.cell(&parent) else {
            break;
        };
        if !parent_cell.is_vertex() {
            break;
        }
        let pg = parent_cell.geometry();
        if geom.relative {
            x = pg.x + x * pg.width;
            y = pg.y + y * pg.height;
        } else {
            x += pg.x;
            y += pg.y;
        }
        parent = parent_cell.parent().to_string();
    }
    Some(Rect {
        x,
        y,
        width: width.max(0.0),
        height: height.max(0.0),
    })
}

/// Resolve the absolute origin of a cell's parent (the coordinate space its geometry uses).
pub fn parent_origin(graph: &GraphModel, cell: &Cell) -> Point {
    let mut x = 0.0;
    let mut y = 0.0;
    let mut parent = cell.parent().to_string();
    for _ in 0..MAX_DEPTH {
        let Some(cell) = graph.cell(&parent) else {
            break;
        };
        if !cell.is_vertex() {
            break;
        }
        let g = cell.geometry();
        if g.relative {
            if let Some(over) = graph.cell(cell.parent()) {
                let og = over.geometry();
                x += g.x * og.width;
                y += g.y * og.height;
            }
        } else {
            x += g.x;
            y += g.y;
        }
        parent = cell.parent().to_string();
    }
    (x, y)
}

/// Parse the style of a cell as a `StyleString`.
pub fn style_of(cell: &Cell) -> StyleString {
    cell.style()
}

/// Check whether a page id is already used.
pub fn page_id_exists(pages: &[DrawioPage], id: &str) -> bool {
    pages.iter().any(|p| p.id() == id)
}

/// Generate a unique page id from a prefix.
pub fn unique_page_id(pages: &[DrawioPage], prefix: &str) -> String {
    let base = if prefix.is_empty() { "page" } else { prefix };
    let mut n = 1u32;
    loop {
        let candidate = format!("{base}-{n}");
        if !page_id_exists(pages, &candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// Read a file's bytes with the same limits as `parse`.
pub fn check_file_size(bytes: &[u8]) -> Result<()> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(DrawioError::Limit(format!(
            "file is larger than {MAX_FILE_BYTES} bytes"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_edited_numbers_canonically() {
        assert_eq!(format_number(12.0).unwrap(), "12");
        assert_eq!(format_number(12.5).unwrap(), "12.5");
        assert_eq!(format_number(0.123456789).unwrap(), "0.123457");
        assert_eq!(format_number(-0.0).unwrap(), "0");
        assert!(format_number(f64::NAN).is_err());
        assert!(format_number(1e8).is_err());
    }

    #[test]
    fn absolute_rect_follows_nested_parents() {
        let xml = r#"<mxGraphModel><root>
            <mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="g" value="G" vertex="1" parent="1"><mxGeometry x="100" y="50" width="200" height="100" as="geometry"/></mxCell>
            <mxCell id="a" value="A" vertex="1" parent="g"><mxGeometry x="10" y="20" width="40" height="30" as="geometry"/></mxCell>
        </root></mxGraphModel>"#;
        let doc = DrawioDocument::parse(xml.as_bytes()).expect("parses");
        let rect = doc.absolute_rect(0, "a").unwrap();
        assert_eq!(
            (rect.x, rect.y, rect.width, rect.height),
            (110.0, 70.0, 40.0, 30.0)
        );
    }
}
