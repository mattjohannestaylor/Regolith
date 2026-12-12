//! The JSON Canvas 1.0 document type: reading and writing `.canvas` files without losing anything
//! the file carries.
//!
//! The format is one JSON object with optional `nodes` and `edges` arrays (spec 1.0, 2024-03-11,
//! `jsoncanvas.org/spec/1.0/`). Node array order is z-order, so it is kept exactly. A board written
//! by another tool may hold a node type or a field this build does not understand; compatibility
//! rule 2 says the board must open and save without dropping either, so every known node keeps the
//! fields it did not recognise in [`NodeFrame::extra`], an unknown node type is kept whole as
//! [`CanvasNode::Unknown`] in its original array position, and [`CanvasDoc::extra`] holds unknown
//! top-level fields. Writing re-emits all of them untouched.
//!
//! Reading never panics. Damaged JSON, a top level that is not an object, `nodes` or `edges` that
//! is not an array, a known node or edge whose required field is missing or of the wrong type, and
//! two nodes (or two edges) carrying the same id are refused with a reason; the caller decides
//! whether that means a read-only view. An edge whose ends name no node in the board is *not*
//! refused: consumers look its ends up by id and skip it when there is no such node. A node whose
//! `type` is absent, not a string, or not one of the four known types is *not* refused: it becomes
//! [`CanvasNode::Unknown`] and is written back as it came in.
//!
//! Coordinates and sizes are stored as `i64` board pixels. A JSON number that is not an integer is
//! rounded half away from zero when the document is read, so a write always emits integers.
//!
//! Only array order is meaningful (it is z-order); the order of keys inside an object is not, and
//! writing emits a stable key order rather than the one the file happened to use. A JSON `null`
//! for an optional field is read as "absent", the one case where dropping the key loses nothing;
//! `null` for a required field is refused like any other wrong type.
//!
//! A `text` node's Markdown stays inline in its `text` field (ticket §5, Q3): moving it into a file
//! would turn an Obsidian text card into a file card on the next save.

use std::collections::HashSet;

use serde_json::{Map, Value};

/// A rectangle in board pixels: the `x`, `y`, `width` and `height` every node carries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CanvasRect {
    /// The left edge, in board pixels.
    pub x: i64,
    /// The top edge, in board pixels.
    pub y: i64,
    /// The width, in board pixels.
    pub width: i64,
    /// The height, in board pixels.
    pub height: i64,
}

impl CanvasRect {
    /// A rectangle at the given position and size.
    pub fn new(x: i64, y: i64, width: i64, height: i64) -> CanvasRect {
        CanvasRect {
            x,
            y,
            width,
            height,
        }
    }
}

/// The fields every node carries, plus the fields this build does not understand.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeFrame {
    /// The node's unique id inside the board.
    pub id: String,
    /// The left edge, in board pixels.
    pub x: i64,
    /// The top edge, in board pixels.
    pub y: i64,
    /// The width, in board pixels.
    pub width: i64,
    /// The height, in board pixels.
    pub height: i64,
    /// A hex colour such as `#FF0000`, or a preset `1`–`6`. The preset values are deliberately not
    /// fixed by the spec, so they are kept as the file wrote them.
    pub color: Option<String>,
    /// Fields this build does not know, kept verbatim and re-emitted on write (compatibility rule 2).
    pub extra: Map<String, Value>,
}

impl NodeFrame {
    /// A frame for a node this build created: no colour and no unknown fields.
    pub fn new(id: impl Into<String>, rect: CanvasRect) -> NodeFrame {
        NodeFrame {
            id: id.into(),
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
            color: None,
            extra: Map::new(),
        }
    }
}

/// A `text` node: a card of Markdown whose text stays inline in the board file.
#[derive(Clone, Debug, PartialEq)]
pub struct TextNode {
    /// The node's id, position, size and colour.
    pub frame: NodeFrame,
    /// The card's Markdown, kept exactly as the file wrote it.
    pub text: String,
}

impl TextNode {
    /// A text card.
    pub fn new(frame: NodeFrame, text: impl Into<String>) -> TextNode {
        TextNode {
            frame,
            text: text.into(),
        }
    }
}

/// A `file` node: a card that shows a file already in the vault.
#[derive(Clone, Debug, PartialEq)]
pub struct FileNode {
    /// The node's id, position, size and colour.
    pub frame: NodeFrame,
    /// The path of the file, relative to the vault root.
    pub file: String,
    /// An optional `#heading` or `#^block` inside that file.
    pub subpath: Option<String>,
}

impl FileNode {
    /// A file card pointing at a vault path, with no subpath.
    pub fn new(frame: NodeFrame, file: impl Into<String>) -> FileNode {
        FileNode {
            frame,
            file: file.into(),
            subpath: None,
        }
    }
}

/// A `link` node: a card showing a URL that opens in the browser.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkNode {
    /// The node's id, position, size and colour.
    pub frame: NodeFrame,
    /// The URL the card points at.
    pub url: String,
}

impl LinkNode {
    /// A link card.
    pub fn new(frame: NodeFrame, url: impl Into<String>) -> LinkNode {
        LinkNode {
            frame,
            url: url.into(),
        }
    }
}

/// A `group` node: a labelled container drawn behind the cards inside it.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupNode {
    /// The node's id, position, size and colour.
    pub frame: NodeFrame,
    /// The group's optional label.
    pub label: Option<String>,
    /// The path of a background image, inside the vault.
    pub background: Option<String>,
    /// How that background image is fitted.
    pub background_style: Option<BackgroundStyle>,
}

impl GroupNode {
    /// An unlabelled group with no background.
    pub fn new(frame: NodeFrame) -> GroupNode {
        GroupNode {
            frame,
            label: None,
            background: None,
            background_style: None,
        }
    }
}

/// A node of the board. Array order in [`CanvasDoc::nodes`] is z-order: the first is bottom-most.
#[derive(Clone, Debug, PartialEq)]
pub enum CanvasNode {
    /// A Markdown card.
    Text(TextNode),
    /// A card for a vault file.
    File(FileNode),
    /// A card for a URL.
    Link(LinkNode),
    /// A container behind other cards.
    Group(GroupNode),
    /// A node type this build does not understand, kept as the raw JSON value in its original
    /// position so a save writes it back unchanged.
    Unknown(Value),
}

impl CanvasNode {
    /// The node's frame, or `None` for an [`CanvasNode::Unknown`] node, whose fields this build has
    /// not interpreted.
    pub fn frame(&self) -> Option<&NodeFrame> {
        match self {
            CanvasNode::Text(node) => Some(&node.frame),
            CanvasNode::File(node) => Some(&node.frame),
            CanvasNode::Link(node) => Some(&node.frame),
            CanvasNode::Group(node) => Some(&node.frame),
            CanvasNode::Unknown(_) => None,
        }
    }

    /// The node's frame for moving or resizing, or `None` for an unknown node.
    pub fn frame_mut(&mut self) -> Option<&mut NodeFrame> {
        match self {
            CanvasNode::Text(node) => Some(&mut node.frame),
            CanvasNode::File(node) => Some(&mut node.frame),
            CanvasNode::Link(node) => Some(&mut node.frame),
            CanvasNode::Group(node) => Some(&mut node.frame),
            CanvasNode::Unknown(_) => None,
        }
    }

    /// The node's id, or `""` for an unknown node whose value carries no string `id`.
    pub fn id(&self) -> &str {
        match self {
            CanvasNode::Text(node) => &node.frame.id,
            CanvasNode::File(node) => &node.frame.id,
            CanvasNode::Link(node) => &node.frame.id,
            CanvasNode::Group(node) => &node.frame.id,
            CanvasNode::Unknown(value) => value.get("id").and_then(Value::as_str).unwrap_or(""),
        }
    }

    /// The spec's type name: `text`, `file`, `link`, `group`, or `unknown`.
    pub fn kind_name(&self) -> &'static str {
        match self {
            CanvasNode::Text(_) => "text",
            CanvasNode::File(_) => "file",
            CanvasNode::Link(_) => "link",
            CanvasNode::Group(_) => "group",
            CanvasNode::Unknown(_) => "unknown",
        }
    }

    /// The node's position and size, or `None` for an unknown node.
    pub fn rect(&self) -> Option<CanvasRect> {
        self.frame().map(|frame| CanvasRect {
            x: frame.x,
            y: frame.y,
            width: frame.width,
            height: frame.height,
        })
    }

    /// The node's colour, if any.
    pub fn color(&self) -> Option<&str> {
        self.frame().and_then(|frame| frame.color.as_deref())
    }

    fn to_value(&self) -> Value {
        match self {
            CanvasNode::Text(node) => {
                let mut map = node.frame.object("text");
                map.insert("text".into(), Value::String(node.text.clone()));
                finish(map, &node.frame.extra)
            }
            CanvasNode::File(node) => {
                let mut map = node.frame.object("file");
                map.insert("file".into(), Value::String(node.file.clone()));
                if let Some(subpath) = &node.subpath {
                    map.insert("subpath".into(), Value::String(subpath.clone()));
                }
                finish(map, &node.frame.extra)
            }
            CanvasNode::Link(node) => {
                let mut map = node.frame.object("link");
                map.insert("url".into(), Value::String(node.url.clone()));
                finish(map, &node.frame.extra)
            }
            CanvasNode::Group(node) => {
                let mut map = node.frame.object("group");
                if let Some(label) = &node.label {
                    map.insert("label".into(), Value::String(label.clone()));
                }
                if let Some(background) = &node.background {
                    map.insert("background".into(), Value::String(background.clone()));
                }
                if let Some(style) = &node.background_style {
                    map.insert(
                        "backgroundStyle".into(),
                        Value::String(style.as_str().to_string()),
                    );
                }
                finish(map, &node.frame.extra)
            }
            // The raw value is written back exactly as it was read.
            CanvasNode::Unknown(value) => value.clone(),
        }
    }
}

impl NodeFrame {
    /// The common fields of a node, in a fresh object.
    fn object(&self, kind: &str) -> Map<String, Value> {
        let mut map = Map::new();
        map.insert("id".into(), Value::String(self.id.clone()));
        map.insert("type".into(), Value::String(kind.to_string()));
        map.insert("x".into(), Value::from(self.x));
        map.insert("y".into(), Value::from(self.y));
        map.insert("width".into(), Value::from(self.width));
        map.insert("height".into(), Value::from(self.height));
        if let Some(color) = &self.color {
            map.insert("color".into(), Value::String(color.clone()));
        }
        map
    }
}

/// Add the fields this build did not understand. They never override a known field: a known field
/// is what the document holds.
fn finish(mut map: Map<String, Value>, extra: &Map<String, Value>) -> Value {
    for (key, value) in extra {
        map.entry(key.clone()).or_insert_with(|| value.clone());
    }
    Value::Object(map)
}

/// The side of a node an edge starts or ends on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Side {
    /// The top edge.
    Top,
    /// The right edge.
    Right,
    /// The bottom edge.
    Bottom,
    /// The left edge.
    Left,
    /// A value this build does not know, kept so a save writes it back.
    Other(String),
}

impl Side {
    /// Read a side from the file's spelling.
    pub fn parse(value: &str) -> Side {
        match value {
            "top" => Side::Top,
            "right" => Side::Right,
            "bottom" => Side::Bottom,
            "left" => Side::Left,
            other => Side::Other(other.to_string()),
        }
    }

    /// The spec's spelling of this side.
    pub fn as_str(&self) -> &str {
        match self {
            Side::Top => "top",
            Side::Right => "right",
            Side::Bottom => "bottom",
            Side::Left => "left",
            Side::Other(value) => value,
        }
    }
}

/// The shape at one end of an edge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EdgeEnd {
    /// No shape.
    None,
    /// An arrowhead.
    Arrow,
    /// A value this build does not know, kept so a save writes it back.
    Other(String),
}

impl EdgeEnd {
    /// Read an end shape from the file's spelling.
    pub fn parse(value: &str) -> EdgeEnd {
        match value {
            "none" => EdgeEnd::None,
            "arrow" => EdgeEnd::Arrow,
            other => EdgeEnd::Other(other.to_string()),
        }
    }

    /// The spec's spelling of this shape.
    pub fn as_str(&self) -> &str {
        match self {
            EdgeEnd::None => "none",
            EdgeEnd::Arrow => "arrow",
            EdgeEnd::Other(value) => value,
        }
    }
}

/// How a group's background image is fitted into the group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackgroundStyle {
    /// Fill the whole width and height.
    Cover,
    /// Keep the image's aspect ratio.
    Ratio,
    /// Repeat the image in both directions.
    Repeat,
    /// A value this build does not know, kept so a save writes it back.
    Other(String),
}

impl BackgroundStyle {
    /// Read a background style from the file's spelling.
    pub fn parse(value: &str) -> BackgroundStyle {
        match value {
            "cover" => BackgroundStyle::Cover,
            "ratio" => BackgroundStyle::Ratio,
            "repeat" => BackgroundStyle::Repeat,
            other => BackgroundStyle::Other(other.to_string()),
        }
    }

    /// The spec's spelling of this style.
    pub fn as_str(&self) -> &str {
        match self {
            BackgroundStyle::Cover => "cover",
            BackgroundStyle::Ratio => "ratio",
            BackgroundStyle::Repeat => "repeat",
            BackgroundStyle::Other(value) => value,
        }
    }
}

/// A line between two nodes.
#[derive(Clone, Debug, PartialEq)]
pub struct CanvasEdge {
    /// The edge's unique id inside the board.
    pub id: String,
    /// The id of the node the line starts at.
    pub from_node: String,
    /// The id of the node the line ends at.
    pub to_node: String,
    /// The side of the start node, if the file names one.
    pub from_side: Option<Side>,
    /// The side of the end node, if the file names one.
    pub to_side: Option<Side>,
    /// The shape at the start; the spec defaults it to `none` when absent.
    pub from_end: Option<EdgeEnd>,
    /// The shape at the end; the spec defaults it to `arrow` when absent.
    pub to_end: Option<EdgeEnd>,
    /// A hex colour or a preset `1`–`6`.
    pub color: Option<String>,
    /// The text drawn at the line's midpoint.
    pub label: Option<String>,
    /// Fields this build does not know, kept verbatim and re-emitted on write.
    pub extra: Map<String, Value>,
}

impl CanvasEdge {
    /// An edge with no sides, ends, colour or label.
    pub fn new(
        id: impl Into<String>,
        from_node: impl Into<String>,
        to_node: impl Into<String>,
    ) -> CanvasEdge {
        CanvasEdge {
            id: id.into(),
            from_node: from_node.into(),
            to_node: to_node.into(),
            from_side: None,
            to_side: None,
            from_end: None,
            to_end: None,
            color: None,
            label: None,
            extra: Map::new(),
        }
    }

    /// The shape at the start of the line, with the spec's default (`none`) applied.
    pub fn from_shape(&self) -> &EdgeEnd {
        const NONE: EdgeEnd = EdgeEnd::None;
        self.from_end.as_ref().unwrap_or(&NONE)
    }

    /// The shape at the end of the line, with the spec's default (`arrow`) applied.
    pub fn to_shape(&self) -> &EdgeEnd {
        const ARROW: EdgeEnd = EdgeEnd::Arrow;
        self.to_end.as_ref().unwrap_or(&ARROW)
    }

    fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("id".into(), Value::String(self.id.clone()));
        map.insert("fromNode".into(), Value::String(self.from_node.clone()));
        map.insert("toNode".into(), Value::String(self.to_node.clone()));
        if let Some(side) = &self.from_side {
            map.insert("fromSide".into(), Value::String(side.as_str().to_string()));
        }
        if let Some(side) = &self.to_side {
            map.insert("toSide".into(), Value::String(side.as_str().to_string()));
        }
        if let Some(end) = &self.from_end {
            map.insert("fromEnd".into(), Value::String(end.as_str().to_string()));
        }
        if let Some(end) = &self.to_end {
            map.insert("toEnd".into(), Value::String(end.as_str().to_string()));
        }
        if let Some(color) = &self.color {
            map.insert("color".into(), Value::String(color.clone()));
        }
        if let Some(label) = &self.label {
            map.insert("label".into(), Value::String(label.clone()));
        }
        finish(map, &self.extra)
    }
}

/// A JSON Canvas 1.0 board: the document behind one `.canvas` file.
///
/// Node array order is z-order and is preserved exactly. Unknown top-level fields live in
/// [`CanvasDoc::extra`]; unknown fields of known nodes live in [`NodeFrame::extra`]; edges keep
/// theirs in [`CanvasEdge::extra`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CanvasDoc {
    /// The board's cards, bottom-most first.
    pub nodes: Vec<CanvasNode>,
    /// The lines between the cards.
    pub edges: Vec<CanvasEdge>,
    /// Top-level fields this build does not know, kept verbatim and re-emitted on write.
    pub extra: Map<String, Value>,
}

impl CanvasDoc {
    /// Read a `.canvas` file.
    ///
    /// Returns a reason as a `String` when the text cannot be read without losing something: it is
    /// not JSON, the top level is not an object, `nodes` or `edges` is not an array, a known
    /// node or edge has a required field that is missing or of the wrong type, or two nodes or two
    /// edges carry the same id (consumers address both by id, so a duplicate would be edited
    /// through its first match and written back ambiguous). An edge naming a node that is not in
    /// the board is tolerated, not refused. The caller decides what that means for the surface (a
    /// read-only view with the reason); the document never guesses and never rewrites.
    ///
    /// A UTF-8 byte-order mark is tolerated, since a text file may carry one and it is not content.
    /// A node whose `type` is unknown becomes [`CanvasNode::Unknown`] instead of an error.
    pub fn parse(input: &str) -> Result<CanvasDoc, String> {
        let input = input.strip_prefix('\u{feff}').unwrap_or(input);
        let value: Value = serde_json::from_str(input)
            .map_err(|error| format!("the canvas file is not valid JSON ({error})"))?;
        let Value::Object(mut top) = value else {
            return Err("a canvas file must be a JSON object".to_string());
        };
        let nodes = match top.remove("nodes") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => {
                let mut nodes = Vec::with_capacity(items.len());
                for (index, item) in items.into_iter().enumerate() {
                    nodes.push(parse_node(item, index)?);
                }
                nodes
            }
            Some(_) => return Err("`nodes` must be an array of nodes".to_string()),
        };
        let edges = match top.remove("edges") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => {
                let mut edges = Vec::with_capacity(items.len());
                for (index, item) in items.into_iter().enumerate() {
                    edges.push(parse_edge(item, index)?);
                }
                edges
            }
            Some(_) => return Err("`edges` must be an array of edges".to_string()),
        };
        // Node and edge ids are how consumers address them, so a duplicate would make edits hit
        // the first match and leave the second unreachable; refuse rather than guess which one a
        // later write-back means. An unknown node counts only when it carries a string id: one
        // without an id has nothing to collide with. Edges naming absent nodes are tolerated.
        {
            let mut seen: HashSet<&str> = HashSet::new();
            for (index, node) in nodes.iter().enumerate() {
                if let Some(id) = node_id(node)
                    && !seen.insert(id)
                {
                    return Err(format!(
                        "node {index} (id {id:?}): this id is already used by an earlier node, \
                         and node ids must be unique"
                    ));
                }
            }
        }
        {
            let mut seen: HashSet<&str> = HashSet::new();
            for (index, edge) in edges.iter().enumerate() {
                if !seen.insert(edge.id.as_str()) {
                    return Err(format!(
                        "edge {index} (id {:?}): this id is already used by an earlier edge, \
                         and edge ids must be unique",
                        edge.id
                    ));
                }
            }
        }
        Ok(CanvasDoc {
            nodes,
            edges,
            extra: top,
        })
    }

    /// Write the board as the `.canvas` file's text: JSON Canvas 1.0, coordinates as integers,
    /// unknown nodes and fields exactly as they were read.
    ///
    /// The text is pretty-printed with two-space indents and has no trailing newline; the caller
    /// owns the bytes it writes. Serialising a [`Value`] cannot fail, so this cannot fail either.
    pub fn to_json_string(&self) -> String {
        serde_json::to_string_pretty(&self.to_value())
            .expect("a canvas document holds only JSON values")
    }

    /// Point every carried vault path at its moved location (canvas rename rewriting,
    /// D341): a file card's `file` and a group's `background` — the two path fields the
    /// model interprets — are rewritten when `from` moved to `to`, by the vault rename's
    /// own rule (exact match, or `from` as a folder prefix). A card's `subpath` is never
    /// touched (it qualifies the same file), and text/unknown nodes keep their bytes:
    /// rewriting inside them would need a second mechanism (text-card inline links) or
    /// violate the unknown-preservation discipline. Returns how many nodes changed; a
    /// board with no match is untouched, so callers never re-serialise it.
    pub fn rewrite_file_paths(&mut self, from: &str, to: &str) -> usize {
        fn mapped(path: &str, from: &str, to: &str) -> Option<String> {
            if path == from {
                Some(to.to_string())
            } else {
                path.strip_prefix(from)
                    .and_then(|r| r.strip_prefix('/'))
                    .map(|rest| format!("{to}/{rest}"))
            }
        }
        let mut changed = 0;
        for node in &mut self.nodes {
            let slot = match node {
                CanvasNode::File(card) => Some(&mut card.file),
                CanvasNode::Group(group) => group.background.as_mut(),
                _ => None,
            };
            if let Some(slot) = slot
                && let Some(next) = mapped(slot, from, to)
            {
                *slot = next;
                changed += 1;
            }
        }
        changed
    }

    /// Whether the board has no nodes and no edges. `{}` reads as an empty board.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.edges.is_empty()
    }

    fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            "nodes".into(),
            Value::Array(self.nodes.iter().map(CanvasNode::to_value).collect()),
        );
        map.insert(
            "edges".into(),
            Value::Array(self.edges.iter().map(CanvasEdge::to_value).collect()),
        );
        // An unknown top-level field from the file is written back first; a caller cannot make one
        // shadow `nodes` or `edges`.
        for (key, value) in &self.extra {
            map.entry(key.clone()).or_insert_with(|| value.clone());
        }
        Value::Object(map)
    }
}

/// The four node types the spec defines.
#[derive(Clone, Copy)]
enum NodeKind {
    Text,
    File,
    Link,
    Group,
}

fn node_kind(name: &str) -> Option<NodeKind> {
    match name {
        "text" => Some(NodeKind::Text),
        "file" => Some(NodeKind::File),
        "link" => Some(NodeKind::Link),
        "group" => Some(NodeKind::Group),
        _ => None,
    }
}

/// The id a node carries for the duplicate-id check: a known node's id, or an unknown node's
/// string `id` when it has one. `None` for an unknown node with no string id, which cannot collide.
fn node_id(node: &CanvasNode) -> Option<&str> {
    match node {
        CanvasNode::Unknown(value) => value.get("id").and_then(Value::as_str),
        _ => Some(node.id()),
    }
}

/// Read one node. A node this build cannot type is kept whole, in place; a known type whose
/// required fields are damaged is refused, because writing it back would mean guessing.
fn parse_node(value: Value, index: usize) -> Result<CanvasNode, String> {
    let Value::Object(mut obj) = value else {
        return Ok(CanvasNode::Unknown(value));
    };
    let Some(kind) = obj.get("type").and_then(Value::as_str).and_then(node_kind) else {
        return Ok(CanvasNode::Unknown(Value::Object(obj)));
    };
    obj.remove("type");
    let at = format!("node {index}");
    let mut frame = take_frame(&mut obj, &at)?;
    let at = format!("node {index} (id {:?})", frame.id);
    let node = match kind {
        NodeKind::Text => {
            let text = take_string(&mut obj, "text", &at)?;
            frame.extra = obj;
            CanvasNode::Text(TextNode { frame, text })
        }
        NodeKind::File => {
            let file = take_string(&mut obj, "file", &at)?;
            let subpath = take_optional_string(&mut obj, "subpath", &at)?;
            frame.extra = obj;
            CanvasNode::File(FileNode {
                frame,
                file,
                subpath,
            })
        }
        NodeKind::Link => {
            let url = take_string(&mut obj, "url", &at)?;
            frame.extra = obj;
            CanvasNode::Link(LinkNode { frame, url })
        }
        NodeKind::Group => {
            let label = take_optional_string(&mut obj, "label", &at)?;
            let background = take_optional_string(&mut obj, "background", &at)?;
            let style = take_optional_string(&mut obj, "backgroundStyle", &at)?;
            frame.extra = obj;
            CanvasNode::Group(GroupNode {
                frame,
                label,
                background,
                background_style: style.map(|value| BackgroundStyle::parse(&value)),
            })
        }
    };
    Ok(node)
}

/// Read the fields every node carries. The caller removes `type` first; what remains after this is
/// the type's own fields plus the fields this build does not understand.
fn take_frame(obj: &mut Map<String, Value>, at: &str) -> Result<NodeFrame, String> {
    let id = take_string(obj, "id", at)?;
    let at = format!("{at} (id {id:?})");
    Ok(NodeFrame {
        id,
        x: take_int(obj, "x", &at)?,
        y: take_int(obj, "y", &at)?,
        width: take_int(obj, "width", &at)?,
        height: take_int(obj, "height", &at)?,
        color: take_optional_string(obj, "color", &at)?,
        extra: Map::new(),
    })
}

/// Read one edge.
fn parse_edge(value: Value, index: usize) -> Result<CanvasEdge, String> {
    let at = format!("edge {index}");
    let Value::Object(mut obj) = value else {
        return Err(format!("{at}: an edge must be a JSON object"));
    };
    let id = take_string(&mut obj, "id", &at)?;
    let at = format!("edge {index} (id {id:?})");
    let from_node = take_string(&mut obj, "fromNode", &at)?;
    let to_node = take_string(&mut obj, "toNode", &at)?;
    let from_side = take_optional_string(&mut obj, "fromSide", &at)?;
    let to_side = take_optional_string(&mut obj, "toSide", &at)?;
    let from_end = take_optional_string(&mut obj, "fromEnd", &at)?;
    let to_end = take_optional_string(&mut obj, "toEnd", &at)?;
    Ok(CanvasEdge {
        id,
        from_node,
        to_node,
        from_side: from_side.map(|value| Side::parse(&value)),
        to_side: to_side.map(|value| Side::parse(&value)),
        from_end: from_end.map(|value| EdgeEnd::parse(&value)),
        to_end: to_end.map(|value| EdgeEnd::parse(&value)),
        color: take_optional_string(&mut obj, "color", &at)?,
        label: take_optional_string(&mut obj, "label", &at)?,
        extra: obj,
    })
}

/// Take a required string field.
fn take_string(obj: &mut Map<String, Value>, key: &str, at: &str) -> Result<String, String> {
    match obj.remove(key) {
        Some(Value::String(value)) => Ok(value),
        Some(_) => Err(format!("{at}: `{key}` must be a string")),
        None => Err(format!("{at}: `{key}` is missing")),
    }
}

/// Take an optional string field. A JSON `null` means the field is absent, which loses nothing.
fn take_optional_string(
    obj: &mut Map<String, Value>,
    key: &str,
    at: &str,
) -> Result<Option<String>, String> {
    match obj.remove(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value)),
        Some(_) => Err(format!("{at}: `{key}` must be a string")),
    }
}

/// Take a required pixel coordinate, rounded to an integer.
fn take_int(obj: &mut Map<String, Value>, key: &str, at: &str) -> Result<i64, String> {
    match obj.remove(key) {
        // An integer the file already wrote as an integer is taken exactly: through `f64` the
        // values past 2^53 would come back rounded to a different board position.
        Some(Value::Number(number)) => match number.as_i64() {
            Some(exact) => Ok(exact),
            None => number.as_f64().and_then(round_pixels).ok_or_else(|| {
                format!("{at}: `{key}` is outside the pixel range this build stores")
            }),
        },
        Some(_) => Err(format!("{at}: `{key}` must be a number")),
        None => Err(format!("{at}: `{key}` is missing")),
    }
}

/// Round a board coordinate to whole pixels, half away from zero. `None` when the value cannot be a
/// pixel count at all (not finite, or past `i64`); accepting it would silently move the card.
fn round_pixels(value: f64) -> Option<i64> {
    let rounded = value.round();
    if rounded.is_finite() && rounded >= i64::MIN as f64 && rounded < i64::MAX as f64 {
        Some(rounded as i64)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SPEC_FIELDS: &str = r##"{
      "nodes": [
        {"id":"t1","type":"text","x":-40,"y":20,"width":250,"height":140,"text":"Hello **world**","color":"4"},
        {"id":"f1","type":"file","x":0,"y":0,"width":400,"height":300,"file":"notes/Plan.md","subpath":"#Today","color":"#FF0000"},
        {"id":"l1","type":"link","x":10,"y":10,"width":300,"height":100,"url":"https://example.com/a?b=c"},
        {"id":"g1","type":"group","x":-100,"y":-100,"width":800,"height":600,"label":"Ideas","background":"img/paper.png","backgroundStyle":"cover"}
      ],
      "edges": [
        {"id":"e1","fromNode":"t1","toNode":"f1","fromSide":"right","toSide":"top","fromEnd":"none","toEnd":"arrow","color":"#FF0000","label":"because"}
      ]
    }"##;

    #[test]
    fn the_specs_fields_are_read() {
        let doc = CanvasDoc::parse(SPEC_FIELDS).expect("the spec's fields are read");
        assert_eq!(doc.nodes.len(), 4);
        assert_eq!(doc.edges.len(), 1);

        let CanvasNode::Text(text) = &doc.nodes[0] else {
            panic!("a text node: {:?}", doc.nodes[0]);
        };
        assert_eq!(text.frame.id, "t1");
        assert_eq!(
            doc.nodes[0].rect(),
            Some(CanvasRect::new(-40, 20, 250, 140))
        );
        assert_eq!(text.frame.color.as_deref(), Some("4"));
        assert_eq!(text.text, "Hello **world**");

        let CanvasNode::File(file) = &doc.nodes[1] else {
            panic!("a file node: {:?}", doc.nodes[1]);
        };
        assert_eq!(file.file, "notes/Plan.md");
        assert_eq!(file.subpath.as_deref(), Some("#Today"));
        assert_eq!(file.frame.color.as_deref(), Some("#FF0000"));

        let CanvasNode::Link(link) = &doc.nodes[2] else {
            panic!("a link node: {:?}", doc.nodes[2]);
        };
        assert_eq!(link.url, "https://example.com/a?b=c");

        let CanvasNode::Group(group) = &doc.nodes[3] else {
            panic!("a group node: {:?}", doc.nodes[3]);
        };
        assert_eq!(group.label.as_deref(), Some("Ideas"));
        assert_eq!(group.background.as_deref(), Some("img/paper.png"));
        assert_eq!(group.background_style, Some(BackgroundStyle::Cover));

        let edge = &doc.edges[0];
        assert_eq!(edge.id, "e1");
        assert_eq!(
            (edge.from_node.as_str(), edge.to_node.as_str()),
            ("t1", "f1")
        );
        assert_eq!(edge.from_side, Some(Side::Right));
        assert_eq!(edge.to_side, Some(Side::Top));
        assert_eq!(edge.from_end, Some(EdgeEnd::None));
        assert_eq!(edge.to_end, Some(EdgeEnd::Arrow));
        assert_eq!(edge.color.as_deref(), Some("#FF0000"));
        assert_eq!(edge.label.as_deref(), Some("because"));

        assert_eq!(doc.nodes[0].kind_name(), "text");
        assert_eq!(doc.nodes[1].kind_name(), "file");
        assert_eq!(doc.nodes[2].kind_name(), "link");
        assert_eq!(doc.nodes[3].kind_name(), "group");
        assert_eq!(doc.nodes[2].id(), "l1");
        assert_eq!(doc.nodes[3].color(), None);
    }

    #[test]
    fn an_absent_from_end_is_none_and_an_absent_to_end_is_an_arrow() {
        let doc = CanvasDoc::parse(r#"{"edges":[{"id":"e","fromNode":"a","toNode":"b"}]}"#)
            .expect("edges need only their ids");
        let edge = &doc.edges[0];
        assert_eq!(edge.from_shape(), &EdgeEnd::None);
        assert_eq!(edge.to_shape(), &EdgeEnd::Arrow);
        assert_eq!(edge.from_side, None);
        assert_eq!(edge.to_side, None);
        assert_eq!(edge.label, None);
    }

    #[test]
    fn an_empty_object_is_an_empty_board() {
        let doc = CanvasDoc::parse("{}").expect("{} is a valid board");
        assert!(doc.is_empty());
        assert_eq!(doc, CanvasDoc::default());
        let value: Value = serde_json::from_str(&doc.to_json_string()).expect("valid JSON");
        assert_eq!(value, json!({"nodes": [], "edges": []}));
    }

    #[test]
    fn a_node_without_the_optional_arrays_is_an_empty_board() {
        let doc = CanvasDoc::parse(
            r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":1,"height":1,"text":""}]}"#,
        )
        .expect("edges are optional");
        assert_eq!(doc.nodes.len(), 1);
        assert!(doc.edges.is_empty());
    }

    #[test]
    fn an_unknown_node_type_is_kept_in_place() {
        let input = r#"{
          "nodes": [
            {"id":"a","type":"text","x":0,"y":0,"width":10,"height":10,"text":"first"},
            {"id":"b","type":"mermaid","x":50,"y":50,"width":100,"height":100,"source":"graph TD; A-->B"},
            {"id":"c","type":"text","x":200,"y":0,"width":10,"height":10,"text":"last"}
          ]
        }"#;
        let doc = CanvasDoc::parse(input).expect("an unknown type does not refuse the board");
        let CanvasNode::Unknown(raw) = &doc.nodes[1] else {
            panic!("the unknown node stays unknown: {:?}", doc.nodes[1]);
        };
        assert_eq!(raw.get("type").and_then(Value::as_str), Some("mermaid"));
        assert_eq!(doc.nodes[1].kind_name(), "unknown");
        assert_eq!(doc.nodes[1].id(), "b");
        assert_eq!(doc.nodes[1].frame(), None);

        let written = doc.to_json_string();
        let again = CanvasDoc::parse(&written).expect("the written board is readable");
        assert_eq!(again, doc, "the unknown node survived the round trip");
        assert_eq!(again.nodes.len(), 3);
        assert_eq!(again.nodes[1].id(), "b");
        assert!(
            written.find("\"a\"").unwrap() < written.find("\"b\"").unwrap()
                && written.find("\"b\"").unwrap() < written.find("\"c\"").unwrap(),
            "the array order is the z-order: {written}"
        );
    }

    #[test]
    fn unknown_fields_on_a_known_node_and_at_the_top_level_survive() {
        let input = r#"{
          "nodes": [
            {"id":"a","type":"text","x":0,"y":0,"width":10,"height":10,"text":"t","x-regolith":{"pinned":true},"Obsidian":1}
          ],
          "version": 2,
          "x-board": "kept"
        }"#;
        let doc = CanvasDoc::parse(input).expect("unknown fields are not an error");
        let node = doc.nodes[0].frame().expect("a known node");
        assert_eq!(node.extra.get("Obsidian"), Some(&json!(1)));
        assert_eq!(node.extra.get("x-regolith"), Some(&json!({"pinned": true})));
        assert_eq!(doc.extra.get("version"), Some(&json!(2)));
        assert_eq!(doc.extra.get("x-board"), Some(&json!("kept")));

        let again = CanvasDoc::parse(&doc.to_json_string()).expect("readable");
        assert_eq!(again, doc);
        assert_eq!(
            again.nodes[0].frame().unwrap().extra.get("Obsidian"),
            Some(&json!(1))
        );
        assert_eq!(again.extra.get("x-board"), Some(&json!("kept")));
    }

    #[test]
    fn unrecognised_enum_values_round_trip() {
        let input = r#"{
          "nodes": [{"id":"g","type":"group","x":0,"y":0,"width":1,"height":1,"backgroundStyle":"stretch"}],
          "edges": [{"id":"e","fromNode":"g","toNode":"g","fromSide":"diagonal","toEnd":"diamond"}]
        }"#;
        let doc = CanvasDoc::parse(input).expect("an unknown enum value is not an error");
        let CanvasNode::Group(group) = &doc.nodes[0] else {
            panic!("a group");
        };
        assert_eq!(
            group.background_style,
            Some(BackgroundStyle::Other("stretch".into()))
        );
        assert_eq!(doc.edges[0].from_side, Some(Side::Other("diagonal".into())));
        assert_eq!(doc.edges[0].to_end, Some(EdgeEnd::Other("diamond".into())));
        assert_eq!(doc.edges[0].to_shape().as_str(), "diamond");

        let again = CanvasDoc::parse(&doc.to_json_string()).expect("readable");
        assert_eq!(again, doc, "the unknown spellings are written back");
    }

    #[test]
    fn malformed_json_is_refused_with_a_reason() {
        let cases = [
            "",
            "not json",
            "[1, 2]",
            "123",
            r#"{"nodes": "no"}"#,
            r#"{"edges": {}}"#,
            "{ \"nodes\": [ }",
            r#"{"nodes":[{"id":"a","type":"text","y":0,"width":1,"height":1,"text":""}]}"#,
            r#"{"nodes":[{"id":"a","type":"text","x":"0","y":0,"width":1,"height":1,"text":""}]}"#,
            r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":1,"height":1}]}"#,
            r#"{"nodes":[{"id":"a","type":"file","x":0,"y":0,"width":1,"height":1}]}"#,
            r#"{"nodes":[{"id":"a","type":"group","x":0,"y":0,"width":1,"height":1,"backgroundStyle":5}]}"#,
            r#"{"edges":[{"id":"e","fromNode":"a"}]}"#,
            r#"{"edges":[3]}"#,
        ];
        for case in cases {
            let error = CanvasDoc::parse(case).expect_err(case);
            assert!(!error.is_empty(), "a refusal carries a reason: {case}");
        }
        let error = CanvasDoc::parse(r#"{ "nodes": [ }"#).unwrap_err();
        assert!(
            error.contains("not valid JSON"),
            "the reason names the damage: {error}"
        );
        let error = CanvasDoc::parse(
            r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":1,"height":1}]}"#,
        )
        .unwrap_err();
        assert!(
            error.contains("node 0") && error.contains("text"),
            "the reason names the node and field: {error}"
        );
    }

    #[test]
    fn a_node_that_is_not_an_object_is_kept_verbatim() {
        let doc = CanvasDoc::parse(r#"{"nodes":[null,3,"x",{"id":"a","type":"text","x":0,"y":0,"width":1,"height":1,"text":""}]}"#)
            .expect("junk entries are kept, not refused");
        assert_eq!(doc.nodes.len(), 4);
        assert!(matches!(&doc.nodes[0], CanvasNode::Unknown(Value::Null)));
        assert!(matches!(
            &doc.nodes[1],
            CanvasNode::Unknown(Value::Number(_))
        ));
        assert!(matches!(
            &doc.nodes[2],
            CanvasNode::Unknown(Value::String(_))
        ));
        let again = CanvasDoc::parse(&doc.to_json_string()).expect("readable");
        assert_eq!(again, doc);
    }

    #[test]
    fn floating_coordinates_are_rounded_to_integers() {
        let doc = CanvasDoc::parse(
            r#"{"nodes":[{"id":"a","type":"text","x":10.6,"y":-2.5,"width":3.49,"height":1e3,"text":""}]}"#,
        )
        .expect("a float coordinate is rounded, not refused");
        let node = doc.nodes[0].frame().expect("a text node");
        assert_eq!((node.x, node.y, node.width, node.height), (11, -3, 3, 1000));

        let written = doc.to_json_string();
        assert!(
            !written.contains("10.6"),
            "the write emits integers: {written}"
        );
        assert!(
            written.contains("\"x\": 11"),
            "the rounded value is written: {written}"
        );
        let again = CanvasDoc::parse(&written).expect("readable");
        assert_eq!(again, doc);
        assert_eq!(
            again.nodes[0].rect(),
            Some(CanvasRect::new(11, -3, 3, 1000))
        );
    }

    #[test]
    fn markdown_with_quotes_newlines_and_a_wikilink_round_trips() {
        let markdown =
            "\"Quoted\" and 'single'\nsecond line with a [[wikilink|alias]]\n\ttabbed & <tag>";
        let input = json!({
            "nodes": [{
                "id": "t",
                "type": "text",
                "x": 0,
                "y": 0,
                "width": 320,
                "height": 200,
                "text": markdown,
            }]
        })
        .to_string();
        let doc = CanvasDoc::parse(&input).expect("the card reads");
        let CanvasNode::Text(node) = &doc.nodes[0] else {
            panic!("a text card");
        };
        assert_eq!(node.text, markdown);

        let written = doc.to_json_string();
        assert!(
            written.contains("\\n") && written.contains("\\\""),
            "the Markdown is escaped as JSON: {written}"
        );
        let again = CanvasDoc::parse(&written).expect("the written board reads");
        let CanvasNode::Text(node) = &again.nodes[0] else {
            panic!("a text card");
        };
        assert_eq!(node.text, markdown, "the Markdown survived the round trip");
    }

    #[test]
    fn integer_coordinates_past_f64_precision_are_kept_exactly() {
        // 2^53 + 1 has no exact f64 spelling; reading it through f64 would move the card by one.
        let doc = CanvasDoc::parse(
            r#"{"nodes":[{"id":"a","type":"text","x":9007199254740993,"y":-9007199254740993,"width":1,"height":1,"text":""}]}"#,
        )
        .expect("a huge integer coordinate is exact, not refused");
        let node = doc.nodes[0].frame().expect("a text node");
        assert_eq!(
            (node.x, node.y),
            (9_007_199_254_740_993, -9_007_199_254_740_993)
        );
        let again = CanvasDoc::parse(&doc.to_json_string()).expect("readable");
        assert_eq!(again, doc, "the written integer is the one that was read");
    }

    #[test]
    fn a_byte_order_mark_is_tolerated() {
        let doc = CanvasDoc::parse("\u{feff}{}").expect("a BOM is not content");
        assert!(doc.is_empty());
    }

    #[test]
    fn a_written_board_is_pretty_json() {
        let doc = CanvasDoc::parse(SPEC_FIELDS).unwrap();
        let written = doc.to_json_string();
        assert!(!written.ends_with('\n'), "the caller owns the bytes");
        assert!(written.starts_with("{\n  "), "two-space indents: {written}");
        assert_eq!(CanvasDoc::parse(&written).unwrap(), doc);
    }

    #[test]
    fn duplicate_node_ids_are_refused() {
        let input = String::from(
            r#"{"nodes":[
              {"id":"a","type":"text","x":0,"y":0,"width":10,"height":10,"text":"first"},
              {"id":"a","type":"text","x":20,"y":0,"width":10,"height":10,"text":"second"}
            ]}"#,
        );
        let original = input.clone();
        let error = CanvasDoc::parse(&input)
            .expect_err("two nodes sharing an id cannot be addressed unambiguously");
        assert!(
            error.contains("node 1") && error.contains("\"a\"") && error.contains("unique"),
            "the reason names the node, its id and the rule: {error}"
        );
        // Parsing is pure and a refusal produces no document to write, so the content the caller
        // holds is untouched by a refused read.
        assert_eq!(input, original);

        // An unknown node carrying the same string id collides with the known node too.
        let mixed = r#"{"nodes":[
          {"id":"a","type":"text","x":0,"y":0,"width":10,"height":10,"text":"first"},
          {"id":"a","type":"web-embed","x":20,"y":0,"width":10,"height":10}
        ]}"#;
        let error = CanvasDoc::parse(mixed).expect_err("the shared id is refused either way");
        assert!(error.contains("unique"), "{error}");
    }

    #[test]
    fn duplicate_edge_ids_are_refused() {
        let input = String::from(
            r#"{"edges":[
              {"id":"e","fromNode":"a","toNode":"b"},
              {"id":"e","fromNode":"b","toNode":"a"}
            ]}"#,
        );
        let original = input.clone();
        let error = CanvasDoc::parse(&input)
            .expect_err("two edges sharing an id cannot be addressed unambiguously");
        assert!(
            error.contains("edge 1") && error.contains("\"e\"") && error.contains("unique"),
            "the reason names the edge, its id and the rule: {error}"
        );
        assert_eq!(input, original, "a refused parse changes nothing");
    }

    #[test]
    fn a_dangling_edge_still_parses() {
        let doc = CanvasDoc::parse(
            r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":10,"height":10,"text":"one"}],
                "edges":[{"id":"e","fromNode":"a","toNode":"missing"},
                          {"id":"f","fromNode":"gone","toNode":"also-gone"}]}"#,
        )
        .expect("an edge naming no node is skipped by consumers, not refused here");
        assert_eq!(doc.nodes.len(), 1);
        assert_eq!(doc.edges.len(), 2, "both dangling edges are kept");
        assert_eq!(doc.edges[0].to_node, "missing");
        assert_eq!(
            CanvasDoc::parse(&doc.to_json_string()).expect("readable"),
            doc,
            "the dangling edges survive a write and a re-read"
        );
    }

    #[test]
    fn unknown_nodes_without_an_id_do_not_collide() {
        let doc = CanvasDoc::parse(
            r#"{"nodes":[null,3,"x",{"type":"web-embed","x":0,"y":0,"width":10,"height":10}]}"#,
        )
        .expect("nodes with no string id have nothing to collide with");
        assert_eq!(doc.nodes.len(), 4);
    }
}
