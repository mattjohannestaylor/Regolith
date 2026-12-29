//! Edit operations, inverse history, selection and hit-testing for draw.io documents.
//!
//! Every edit checks its target and refuses invalid requests without changing the document.
//! History keeps snapshots bounded by command count and estimated bytes; no-ops take no step.
//!
//! licence: AGPL-3.0-or-later (D102, D369).

use std::collections::{HashMap, HashSet};

use crate::error::{DrawioError, Result};
use crate::limits::{
    MAX_DEPTH, MAX_HISTORY_BYTES, MAX_HISTORY_COMMANDS, MAX_LABEL_BYTES, MAX_WAYPOINTS,
};
use crate::model::{
    Cell, DrawioDocument, DrawioPage, GraphModel, PageForm, Point, Rect, RootNode,
    absolute_rect_of, unique_page_id,
};
use crate::routing::{child_label_anchor, distance_to_polyline, route_edge};
use crate::style::StyleString;
use crate::xml::XmlElement;

/// One layer of the active page, as shown by the layer panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerInfo {
    pub id: String,
    pub name: String,
    pub visible: bool,
}

/// Every top-level layer cell (`parent="0"`, not the structural root) in draw order.
pub fn layers_of(graph: &GraphModel) -> Vec<LayerInfo> {
    graph
        .cells()
        .filter(|cell| cell.id() != "0" && !cell.id().is_empty() && cell.parent() == "0")
        .map(|cell| LayerInfo {
            id: cell.id().to_string(),
            name: if cell.value().is_empty() {
                cell.id().to_string()
            } else {
                cell.value().to_string()
            },
            visible: !is_cell_hidden(graph, cell),
        })
        .collect()
}

/// The top-level layer that owns a cell (which may itself be a layer).
pub fn layer_of(graph: &GraphModel, cell_id: &str) -> Option<String> {
    let mut current = graph.cell(cell_id)?;
    for _ in 0..MAX_DEPTH {
        if current.parent() == "0" {
            return Some(current.id().to_string());
        }
        let parent = current.parent();
        if parent.is_empty() {
            return None;
        }
        current = graph.cell(parent)?;
    }
    None
}

/// Which end of an edge a port edit addresses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeEnd {
    Source,
    Target,
}

/// Z-order movement direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZDirection {
    Front,
    Back,
    Forward,
    Backward,
}

/// One editing command.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    MoveCells {
        page: usize,
        ids: Vec<String>,
        dx: f64,
        dy: f64,
    },
    SetCellGeometry {
        page: usize,
        id: String,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
    ResizeCell {
        page: usize,
        id: String,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
    SetLabel {
        page: usize,
        ids: Vec<String>,
        value: String,
    },
    SetStyle {
        page: usize,
        ids: Vec<String>,
        key: String,
        value: Option<String>,
    },
    SetStyleRaw {
        page: usize,
        ids: Vec<String>,
        raw: String,
    },
    AddVertex {
        page: usize,
        id: Option<String>,
        parent: Option<String>,
        style: String,
        value: String,
        rect: Rect,
    },
    AddEdge {
        page: usize,
        id: Option<String>,
        source: Option<String>,
        target: Option<String>,
        source_point: Option<Point>,
        target_point: Option<Point>,
        parent: Option<String>,
        style: String,
        value: String,
        waypoints: Vec<Point>,
    },
    DeleteCells {
        page: usize,
        ids: Vec<String>,
    },
    ConnectEdge {
        page: usize,
        edge: String,
        source: Option<String>,
        target: Option<String>,
    },
    /// Reattach one edge end, either to a cell or to a free parent-local point. Detaching clears
    /// the cell attribute and writes the endpoint point; attaching clears the old free endpoint.
    ReattachEdgeEnd {
        page: usize,
        edge: String,
        end: EdgeEnd,
        target: Option<String>,
        point: Option<Point>,
    },
    SetEdgeEndPoints {
        page: usize,
        edge: String,
        source_point: Option<Point>,
        target_point: Option<Point>,
    },
    SetWaypoints {
        page: usize,
        edge: String,
        points: Vec<Point>,
    },
    AddWaypoint {
        page: usize,
        edge: String,
        index: Option<usize>,
        point: Point,
    },
    DeleteWaypoint {
        page: usize,
        edge: String,
        index: usize,
    },
    ClearWaypoints {
        page: usize,
        edge: String,
    },
    SetPort {
        page: usize,
        edge: String,
        end: EdgeEnd,
        port: Option<(f64, f64)>,
        offset: Option<(f64, f64)>,
    },
    Group {
        page: usize,
        ids: Vec<String>,
        id: Option<String>,
    },
    Ungroup {
        page: usize,
        id: String,
    },
    Reorder {
        page: usize,
        ids: Vec<String>,
        direction: ZDirection,
    },
    AddLayer {
        page: usize,
        id: Option<String>,
        name: String,
    },
    RenameLayer {
        page: usize,
        layer: String,
        name: String,
    },
    DeleteLayer {
        page: usize,
        layer: String,
    },
    SetLayerVisible {
        page: usize,
        layer: String,
        visible: bool,
    },
    MoveToLayer {
        page: usize,
        ids: Vec<String>,
        layer: String,
    },
    AddPage {
        id: Option<String>,
        name: Option<String>,
        after: Option<usize>,
    },
    RenamePage {
        page: usize,
        name: String,
    },
    DuplicatePage {
        page: usize,
        id: Option<String>,
        name: Option<String>,
    },
    DeletePage {
        page: usize,
    },
}

/// What an edit did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditResult {
    pub changed: bool,
    pub description: String,
    pub created: Vec<String>,
}

impl EditResult {
    fn unchanged() -> Self {
        EditResult {
            changed: false,
            description: String::new(),
            created: Vec::new(),
        }
    }
}

/// The set of selected cells on the active page (view state, not part of the document).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub ids: Vec<String>,
}

impl Selection {
    pub fn contains(&self, id: &str) -> bool {
        self.ids.iter().any(|x| x == id)
    }

    pub fn select_one(&mut self, id: impl Into<String>) {
        self.ids.clear();
        self.ids.push(id.into());
    }

    pub fn toggle(&mut self, id: &str) {
        if let Some(position) = self.ids.iter().position(|x| x == id) {
            self.ids.remove(position);
        } else {
            self.ids.push(id.to_string());
        }
    }

    pub fn set(&mut self, ids: Vec<String>) {
        self.ids = ids;
    }

    pub fn clear(&mut self) {
        self.ids.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
}

/// Bounded per-tab undo/redo history.
#[derive(Clone, Debug)]
pub struct History {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    bytes: usize,
    limit_commands: usize,
    limit_bytes: usize,
}

#[derive(Clone, Debug)]
struct Snapshot {
    doc: DrawioDocument,
    description: String,
    bytes: usize,
}

impl Default for History {
    fn default() -> Self {
        Self::new()
    }
}

impl History {
    pub fn new() -> Self {
        History {
            undo: Vec::new(),
            redo: Vec::new(),
            bytes: 0,
            limit_commands: MAX_HISTORY_COMMANDS,
            limit_bytes: MAX_HISTORY_BYTES,
        }
    }

    pub fn with_limits(limit_commands: usize, limit_bytes: usize) -> Self {
        History {
            undo: Vec::new(),
            redo: Vec::new(),
            bytes: 0,
            limit_commands: limit_commands.max(1),
            limit_bytes: limit_bytes.max(1),
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.bytes = 0;
    }

    /// Apply an edit and push one history step only when the document actually changed.
    pub fn apply(&mut self, doc: &mut DrawioDocument, edit: &Edit) -> Result<EditResult> {
        let before = doc.clone();
        let before_fp = before.semantic_fingerprint();
        let result = match apply_edit(doc, edit) {
            Ok(result) => result,
            Err(error) => {
                *doc = before;
                return Err(error);
            }
        };
        if !result.changed {
            *doc = before;
            return Ok(result);
        }
        let after_fp = doc.semantic_fingerprint();
        if before_fp == after_fp {
            *doc = before;
            return Ok(EditResult::unchanged());
        }
        let bytes = snapshot_bytes(&before);
        self.undo.push(Snapshot {
            doc: before,
            description: result.description.clone(),
            bytes,
        });
        self.bytes += bytes;
        self.redo.clear();
        self.trim();
        Ok(result)
    }

    fn trim(&mut self) {
        while self.undo.len() > self.limit_commands
            || (self.bytes > self.limit_bytes && self.undo.len() > 1)
        {
            if self.undo.is_empty() {
                break;
            }
            let removed = self.undo.remove(0);
            self.bytes = self.bytes.saturating_sub(removed.bytes);
        }
    }

    pub fn undo(&mut self, doc: &mut DrawioDocument) -> Option<String> {
        let snapshot = self.undo.pop()?;
        self.bytes = self.bytes.saturating_sub(snapshot.bytes);
        let current = doc.clone();
        let bytes = snapshot_bytes(&current);
        self.redo.push(Snapshot {
            doc: current,
            description: snapshot.description.clone(),
            bytes,
        });
        let revision = doc.revision.wrapping_add(1);
        *doc = snapshot.doc;
        doc.revision = revision;
        Some(snapshot.description)
    }

    pub fn redo(&mut self, doc: &mut DrawioDocument) -> Option<String> {
        let snapshot = self.redo.pop()?;
        let current = doc.clone();
        let bytes = snapshot_bytes(&current);
        self.undo.push(Snapshot {
            doc: current,
            description: snapshot.description.clone(),
            bytes,
        });
        self.bytes += bytes;
        let revision = doc.revision.wrapping_add(1);
        *doc = snapshot.doc;
        doc.revision = revision;
        self.trim();
        Some(snapshot.description)
    }
}

fn snapshot_bytes(doc: &DrawioDocument) -> usize {
    let mut bytes = doc.raw.len();
    for page in &doc.pages {
        bytes = bytes.saturating_add(page.element.to_xml().len());
        if let Some(graph) = &page.graph {
            bytes = bytes.saturating_add(graph.element.to_xml().len());
        }
    }
    bytes.max(1)
}

fn touch_page(doc: &mut DrawioDocument, page_index: usize) -> Result<&mut DrawioPage> {
    if page_index >= doc.pages.len() {
        return Err(DrawioError::InvalidEdit(format!(
            "page {page_index} does not exist"
        )));
    }
    Ok(&mut doc.pages[page_index])
}

fn edit_page_index(edit: &Edit) -> Option<usize> {
    match edit {
        Edit::MoveCells { page, .. }
        | Edit::SetCellGeometry { page, .. }
        | Edit::ResizeCell { page, .. }
        | Edit::SetLabel { page, .. }
        | Edit::SetStyle { page, .. }
        | Edit::SetStyleRaw { page, .. }
        | Edit::AddVertex { page, .. }
        | Edit::AddEdge { page, .. }
        | Edit::DeleteCells { page, .. }
        | Edit::ConnectEdge { page, .. }
        | Edit::ReattachEdgeEnd { page, .. }
        | Edit::SetEdgeEndPoints { page, .. }
        | Edit::SetWaypoints { page, .. }
        | Edit::AddWaypoint { page, .. }
        | Edit::DeleteWaypoint { page, .. }
        | Edit::ClearWaypoints { page, .. }
        | Edit::SetPort { page, .. }
        | Edit::Group { page, .. }
        | Edit::Ungroup { page, .. }
        | Edit::Reorder { page, .. }
        | Edit::AddLayer { page, .. }
        | Edit::RenameLayer { page, .. }
        | Edit::DeleteLayer { page, .. }
        | Edit::SetLayerVisible { page, .. }
        | Edit::MoveToLayer { page, .. } => Some(*page),
        Edit::AddPage { .. }
        | Edit::RenamePage { .. }
        | Edit::DuplicatePage { .. }
        | Edit::DeletePage { .. } => None,
    }
}

fn ensure_graph(page: &mut DrawioPage) -> &mut GraphModel {
    if page.graph.is_none() {
        page.graph = Some(GraphModel {
            element: XmlElement::new("mxGraphModel"),
            nodes: Vec::new(),
            root_child_index: None,
        });
    }
    let graph = page.graph.as_mut().expect("graph created");
    let has_root = graph.cell("0").is_some();
    if !has_root {
        let root = Cell::new("0", "");
        graph.insert_node(0, RootNode::Cell(root));
    }
    let has_layer = graph
        .cells()
        .any(|c| !c.id().is_empty() && c.id() != "0" && c.parent() == "0");
    if !has_layer {
        let mut id = "1".to_string();
        let mut n = 1u32;
        while graph.cell(&id).is_some() {
            n += 1;
            id = n.to_string();
        }
        let mut layer = Cell::new(&id, "0");
        layer.set_attr("value", "Layer 1");
        let position = graph
            .node_position("0")
            .map(|i| i + 1)
            .unwrap_or(graph.nodes.len());
        graph.insert_node(position, RootNode::Cell(layer));
    }
    graph
}

fn cell_mut<'a>(graph: &'a mut GraphModel, id: &str) -> Result<&'a mut Cell> {
    graph
        .cell_mut(id)
        .ok_or_else(|| DrawioError::InvalidEdit(format!("cell {id} does not exist")))
}

fn unique_cell_id(graph: &GraphModel, requested: Option<&str>) -> String {
    match requested {
        Some(id) if !id.is_empty() && graph.cell(id).is_none() => id.to_string(),
        Some(id) if !id.is_empty() && graph.cell(id).is_some() => {
            let mut n = 1u32;
            loop {
                let candidate = format!("{id}-{n}");
                if graph.cell(&candidate).is_none() {
                    return candidate;
                }
                n += 1;
            }
        }
        _ => graph.next_id(),
    }
}

/// Apply one edit to a document. Invalid targets return `DrawioError::InvalidEdit` unchanged.
pub fn apply_edit(doc: &mut DrawioDocument, edit: &Edit) -> Result<EditResult> {
    let result = apply_edit_inner(doc, edit)?;
    if result.changed
        && let Some(page_index) = edit_page_index(edit)
        && let Some(page) = doc.pages.get_mut(page_index)
        && !page.dirty
    {
        page.dirty = true;
        doc.revision = doc.revision.wrapping_add(1);
    }
    Ok(result)
}

fn apply_edit_inner(doc: &mut DrawioDocument, edit: &Edit) -> Result<EditResult> {
    match edit {
        Edit::MoveCells { page, ids, dx, dy } => {
            if !dx.is_finite() || !dy.is_finite() {
                return Err(DrawioError::InvalidEdit("move must be finite".into()));
            }
            if *dx == 0.0 && *dy == 0.0 {
                return Ok(EditResult::unchanged());
            }
            let page = touch_page(doc, *page)?;
            let graph = ensure_graph(page);
            let selected: HashSet<&str> = ids.iter().map(String::as_str).collect();
            let mut moves: Vec<(String, f64, f64)> = Vec::new();
            for id in ids {
                let cell = graph
                    .cell(id)
                    .ok_or_else(|| DrawioError::InvalidEdit(format!("cell {id} does not exist")))?;
                if !cell.is_vertex() {
                    continue;
                }
                // A selected ancestor moves the descendant; do not move it twice.
                let mut ancestor_selected = false;
                let mut parent = cell.parent().to_string();
                for _ in 0..MAX_DEPTH {
                    if parent.is_empty() {
                        break;
                    }
                    if selected.contains(parent.as_str()) {
                        ancestor_selected = true;
                        break;
                    }
                    parent = graph
                        .cell(&parent)
                        .map(|c| c.parent().to_string())
                        .unwrap_or_default();
                }
                if ancestor_selected {
                    continue;
                }
                let geom = cell.geometry();
                let (nx, ny) = (geom.x + dx, geom.y + dy);
                if !nx.is_finite() || !ny.is_finite() {
                    return Err(DrawioError::InvalidEdit("move is out of range".into()));
                }
                moves.push((id.clone(), nx, ny));
            }
            if moves.is_empty() {
                return Ok(EditResult::unchanged());
            }
            for (id, nx, ny) in &moves {
                cell_mut(graph, id)?.set_position(*nx, *ny)?;
            }
            Ok(EditResult {
                changed: true,
                description: format!("moved {} cell(s)", moves.len()),
                created: Vec::new(),
            })
        }
        Edit::SetCellGeometry {
            page,
            id,
            x,
            y,
            width,
            height,
        } => {
            if !x.is_finite() || !y.is_finite() || !width.is_finite() || !height.is_finite() {
                return Err(DrawioError::InvalidEdit("geometry must be finite".into()));
            }
            if *width < 0.0 || *height < 0.0 {
                return Err(DrawioError::InvalidEdit(
                    "width and height cannot be negative".into(),
                ));
            }
            let page = touch_page(doc, *page)?;
            let graph = ensure_graph(page);
            let cell = cell_mut(graph, id)?;
            let current = cell.geometry();
            if (current.x - x).abs() < 1e-9
                && (current.y - y).abs() < 1e-9
                && (current.width - width).abs() < 1e-9
                && (current.height - height).abs() < 1e-9
            {
                return Ok(EditResult::unchanged());
            }
            cell.set_position(*x, *y)?;
            cell.set_size(*width, *height)?;
            Ok(EditResult {
                changed: true,
                description: "changed geometry".to_string(),
                created: Vec::new(),
            })
        }
        Edit::ResizeCell {
            page,
            id,
            x,
            y,
            width,
            height,
        } => {
            if !x.is_finite() || !y.is_finite() || !width.is_finite() || !height.is_finite() {
                return Err(DrawioError::InvalidEdit("geometry must be finite".into()));
            }
            if *width <= 0.0 || *height <= 0.0 {
                return Err(DrawioError::InvalidEdit(
                    "width and height must be positive".into(),
                ));
            }
            let page = touch_page(doc, *page)?;
            let graph = ensure_graph(page);
            let old_abs = absolute_rect_of(graph, id)
                .ok_or_else(|| DrawioError::InvalidEdit(format!("cell {id} does not exist")))?;
            let parent_origin = graph
                .cell(id)
                .and_then(|c| {
                    let parent = c.parent();
                    if parent.is_empty() {
                        None
                    } else {
                        graph.cell(parent)
                    }
                })
                .and_then(|p| absolute_rect_of(graph, p.id()))
                .map(|r| (r.x, r.y))
                .unwrap_or((0.0, 0.0));
            let new_abs = Rect::new(parent_origin.0 + x, parent_origin.1 + y, *width, *height);
            let old_w = old_abs.width.max(0.001);
            let old_h = old_abs.height.max(0.001);
            let sx = new_abs.width / old_w;
            let sy = new_abs.height / old_h;
            let descendants = descendants_of(graph, id);
            let mut old_rects: HashMap<String, Rect> = HashMap::new();
            for desc in &descendants {
                if let Some(rect) = absolute_rect_of(graph, desc) {
                    old_rects.insert(desc.clone(), rect);
                }
            }
            {
                let cell = cell_mut(graph, id)?;
                cell.set_position(*x, *y)?;
                cell.set_size(*width, *height)?;
            }
            // Scale direct and nested descendants top-down using their old absolute rectangles.
            for desc in &descendants {
                let Some(old) = old_rects.get(desc) else {
                    continue;
                };
                let Some(cell) = graph.cell(desc) else {
                    continue;
                };
                if !cell.is_vertex() {
                    continue;
                }
                let parent_id = cell.parent().to_string();
                let parent_new_abs = if parent_id == *id {
                    Some(new_abs)
                } else if let Some(parent_cell) = graph.cell(&parent_id) {
                    absolute_rect_of(graph, parent_cell.id())
                } else {
                    None
                };
                let Some(parent_new_abs) = parent_new_abs else {
                    continue;
                };
                let child_geom = cell.geometry();
                if child_geom.relative {
                    continue;
                }
                let nx = new_abs.x + (old.x - old_abs.x) * sx - parent_new_abs.x;
                let ny = new_abs.y + (old.y - old_abs.y) * sy - parent_new_abs.y;
                let nw = (old.width * sx).max(1.0);
                let nh = (old.height * sy).max(1.0);
                if let Some(cell) = graph.cell_mut(desc) {
                    cell.set_position(nx, ny)?;
                    cell.set_size(nw, nh)?;
                }
            }
            Ok(EditResult {
                changed: true,
                description: format!("resized {id}"),
                created: Vec::new(),
            })
        }
        Edit::SetLabel { page, ids, value } => {
            if value.len() > MAX_LABEL_BYTES {
                return Err(DrawioError::InvalidEdit(
                    "label is larger than the limit".into(),
                ));
            }
            let page = touch_page(doc, *page)?;
            let graph = ensure_graph(page);
            for id in ids {
                if graph.cell(id).is_none() {
                    return Err(DrawioError::InvalidEdit(format!(
                        "cell {id} does not exist"
                    )));
                }
            }
            let mut changed = false;
            for id in ids {
                let cell = cell_mut(graph, id)?;
                if cell.value() != value.as_str() {
                    cell.set_value(value);
                    changed = true;
                }
            }
            Ok(EditResult {
                changed,
                description: if changed {
                    "changed label".to_string()
                } else {
                    String::new()
                },
                created: Vec::new(),
            })
        }
        Edit::SetStyle {
            page,
            ids,
            key,
            value,
        } => {
            let page = touch_page(doc, *page)?;
            let graph = ensure_graph(page);
            for id in ids {
                if graph.cell(id).is_none() {
                    return Err(DrawioError::InvalidEdit(format!(
                        "cell {id} does not exist"
                    )));
                }
            }
            let mut changed = false;
            for id in ids {
                let cell = cell_mut(graph, id)?;
                let mut style = cell.style();
                let before = style.raw().to_string();
                match value {
                    Some(value) => style.set(key, value),
                    None => style.remove(key),
                }
                if style.raw() != before {
                    cell.set_style(&style);
                    changed = true;
                }
            }
            Ok(EditResult {
                changed,
                description: if changed {
                    format!("set style {key}")
                } else {
                    String::new()
                },
                created: Vec::new(),
            })
        }
        Edit::SetStyleRaw { page, ids, raw } => {
            StyleString::from_raw(raw).map_err(DrawioError::InvalidEdit)?;
            let page = touch_page(doc, *page)?;
            let graph = ensure_graph(page);
            for id in ids {
                if graph.cell(id).is_none() {
                    return Err(DrawioError::InvalidEdit(format!(
                        "cell {id} does not exist"
                    )));
                }
            }
            let mut changed = false;
            for id in ids {
                let cell = cell_mut(graph, id)?;
                if cell.style_raw() != raw.as_str() {
                    cell.set_style_raw(raw);
                    changed = true;
                }
            }
            Ok(EditResult {
                changed,
                description: if changed {
                    "edited raw style".to_string()
                } else {
                    String::new()
                },
                created: Vec::new(),
            })
        }
        Edit::AddVertex {
            page,
            id,
            parent,
            style,
            value,
            rect,
        } => {
            if !rect.x.is_finite()
                || !rect.y.is_finite()
                || !rect.width.is_finite()
                || !rect.height.is_finite()
                || rect.width <= 0.0
                || rect.height <= 0.0
            {
                return Err(DrawioError::InvalidEdit(
                    "new shape needs finite positive bounds".into(),
                ));
            }
            if value.len() > MAX_LABEL_BYTES {
                return Err(DrawioError::InvalidEdit("label is too large".into()));
            }
            let page_ref = touch_page(doc, *page)?;
            let graph = ensure_graph(page_ref);
            let new_id = unique_cell_id(graph, id.as_deref());
            let parent_id = parent.clone().unwrap_or_else(|| {
                graph
                    .cells()
                    .find(|c| !c.id().is_empty() && c.id() != "0" && c.parent() == "0")
                    .map(|c| c.id().to_string())
                    .unwrap_or_else(|| "1".to_string())
            });
            let mut cell = Cell::new(&new_id, &parent_id);
            cell.set_vertex(true);
            cell.set_value(value);
            cell.set_style_raw(if style.is_empty() {
                "rounded=0;whiteSpace=wrap;html=1;"
            } else {
                style.as_str()
            });
            cell.set_position(rect.x, rect.y)?;
            cell.set_size(rect.width.max(1.0), rect.height.max(1.0))?;
            graph.push_cell(cell);
            Ok(EditResult {
                changed: true,
                description: format!("added shape {new_id}"),
                created: vec![new_id],
            })
        }
        Edit::AddEdge {
            page,
            id,
            source,
            target,
            source_point,
            target_point,
            parent,
            style,
            value,
            waypoints,
        } => {
            if waypoints.len() > MAX_WAYPOINTS {
                return Err(DrawioError::Limit("too many waypoints on an edge".into()));
            }
            if value.len() > MAX_LABEL_BYTES {
                return Err(DrawioError::InvalidEdit("label is too large".into()));
            }
            let page_ref = touch_page(doc, *page)?;
            let graph = ensure_graph(page_ref);
            if let Some(s) = source
                && !s.is_empty()
                && graph.cell(s).is_none()
            {
                return Err(DrawioError::InvalidEdit(format!(
                    "edge source {s} does not exist"
                )));
            }
            if let Some(t) = target
                && !t.is_empty()
                && graph.cell(t).is_none()
            {
                return Err(DrawioError::InvalidEdit(format!(
                    "edge target {t} does not exist"
                )));
            }
            let parent_id = parent.clone().unwrap_or_else(|| {
                graph
                    .cells()
                    .find(|c| !c.id().is_empty() && c.id() != "0" && c.parent() == "0")
                    .map(|c| c.id().to_string())
                    .unwrap_or_else(|| "1".to_string())
            });
            let new_id = unique_cell_id(graph, id.as_deref());
            let mut cell = Cell::new(&new_id, &parent_id);
            cell.set_edge(true);
            cell.set_value(value);
            cell.set_style_raw(if style.is_empty() {
                "edgeStyle=orthogonalEdgeStyle;rounded=0;orthogonalLoop=1;jettySize=auto;html=1;"
            } else {
                style.as_str()
            });
            cell.set_relative(true);
            if let Some(s) = source.as_deref().filter(|s| !s.is_empty()) {
                cell.set_source(Some(s));
            }
            if let Some(t) = target.as_deref().filter(|t| !t.is_empty()) {
                cell.set_target(Some(t));
            }
            if source.as_deref().unwrap_or("").is_empty() {
                cell.set_geometry_point("sourcePoint", *source_point)?;
            }
            if target.as_deref().unwrap_or("").is_empty() {
                cell.set_geometry_point("targetPoint", *target_point)?;
            }
            if !waypoints.is_empty() {
                cell.set_waypoints(waypoints)?;
            }
            graph.push_cell(cell);
            Ok(EditResult {
                changed: true,
                description: format!("added edge {new_id}"),
                created: vec![new_id],
            })
        }
        Edit::DeleteCells { page, ids } => {
            if ids.is_empty() {
                return Err(DrawioError::InvalidEdit("no cells selected".into()));
            }
            let page_ref = touch_page(doc, *page)?;
            let graph = ensure_graph(page_ref);
            let mut to_remove: HashSet<String> = HashSet::new();
            for id in ids {
                if graph.cell(id).is_none() {
                    return Err(DrawioError::InvalidEdit(format!(
                        "cell {id} does not exist"
                    )));
                }
                if id == "0" {
                    return Err(DrawioError::InvalidEdit(
                        "the root cell cannot be deleted".into(),
                    ));
                }
                to_remove.insert(id.clone());
                for desc in descendants_of(graph, id) {
                    to_remove.insert(desc);
                }
            }
            // Remove edges attached to any deleted cell and their label children.
            loop {
                let mut added = Vec::new();
                for cell in graph.cells() {
                    let attached = cell.source().is_some_and(|s| to_remove.contains(s))
                        || cell.target().is_some_and(|t| to_remove.contains(t))
                        || to_remove.contains(cell.parent());
                    if attached && !to_remove.contains(cell.id()) && cell.is_edge() {
                        added.push(cell.id().to_string());
                    }
                }
                if added.is_empty() {
                    break;
                }
                for id in added {
                    // Also remove label children of this edge.
                    for desc in descendants_of(graph, &id) {
                        to_remove.insert(desc);
                    }
                    to_remove.insert(id);
                }
            }
            // Remove label cells parented to removed edges.
            let edges_removed: Vec<String> = to_remove
                .iter()
                .filter(|id| graph.cell(id).is_some_and(|c| c.is_edge()))
                .cloned()
                .collect();
            for edge in edges_removed {
                for desc in descendants_of(graph, &edge) {
                    to_remove.insert(desc);
                }
            }
            let count = to_remove.len();
            graph.nodes.retain(|node| match node {
                RootNode::Cell(c) => !to_remove.contains(c.id()),
                RootNode::Unknown(_) => true,
            });
            Ok(EditResult {
                changed: count > 0,
                description: format!("deleted {count} cell(s)"),
                created: Vec::new(),
            })
        }
        Edit::ConnectEdge {
            page,
            edge,
            source,
            target,
        } => {
            let page = touch_page(doc, *page)?;
            let graph = ensure_graph(page);
            if let Some(s) = source.as_deref().filter(|s| !s.is_empty())
                && graph.cell(s).is_none()
            {
                return Err(DrawioError::InvalidEdit(format!(
                    "source {s} does not exist"
                )));
            }
            if let Some(t) = target.as_deref().filter(|t| !t.is_empty())
                && graph.cell(t).is_none()
            {
                return Err(DrawioError::InvalidEdit(format!(
                    "target {t} does not exist"
                )));
            }
            let cell = cell_mut(graph, edge)?;
            if !cell.is_edge() {
                return Err(DrawioError::InvalidEdit(format!(
                    "cell {edge} is not an edge"
                )));
            }
            let before = cell.inner().map(|e| e.to_xml()).unwrap_or_default();
            cell.set_source(source.as_deref());
            cell.set_target(target.as_deref());
            let after = cell.inner().map(|e| e.to_xml()).unwrap_or_default();
            Ok(EditResult {
                changed: before != after,
                description: "reconnected edge".to_string(),
                created: Vec::new(),
            })
        }
        Edit::ReattachEdgeEnd {
            page,
            edge,
            end,
            target,
            point,
        } => {
            if target
                .as_deref()
                .filter(|t| !t.is_empty())
                .is_some_and(|t| t == edge.as_str())
            {
                return Err(DrawioError::InvalidEdit(
                    "an edge cannot be attached to itself".into(),
                ));
            }
            let page = touch_page(doc, *page)?;
            let graph = ensure_graph(page);
            if let Some(t) = target.as_deref().filter(|t| !t.is_empty())
                && graph.cell(t).is_none()
            {
                return Err(DrawioError::InvalidEdit(format!(
                    "edge target {t} does not exist"
                )));
            }
            let cell = cell_mut(graph, edge)?;
            if !cell.is_edge() {
                return Err(DrawioError::InvalidEdit(format!(
                    "cell {edge} is not an edge"
                )));
            }
            let before = cell.inner().map(|e| e.to_xml()).unwrap_or_default();
            let attached = target.as_deref().filter(|t| !t.is_empty());
            match end {
                EdgeEnd::Source => {
                    cell.set_source(attached);
                    if attached.is_some() {
                        cell.set_geometry_point("sourcePoint", None)?;
                    } else {
                        cell.set_geometry_point("sourcePoint", *point)?;
                    }
                }
                EdgeEnd::Target => {
                    cell.set_target(attached);
                    if attached.is_some() {
                        cell.set_geometry_point("targetPoint", None)?;
                    } else {
                        cell.set_geometry_point("targetPoint", *point)?;
                    }
                }
            }
            let after = cell.inner().map(|e| e.to_xml()).unwrap_or_default();
            Ok(EditResult {
                changed: before != after,
                description: if attached.is_some() {
                    "attached edge end".to_string()
                } else {
                    "detached edge end".to_string()
                },
                created: Vec::new(),
            })
        }
        Edit::SetEdgeEndPoints {
            page,
            edge,
            source_point,
            target_point,
        } => {
            let page = touch_page(doc, *page)?;
            let graph = ensure_graph(page);
            let cell = cell_mut(graph, edge)?;
            if !cell.is_edge() {
                return Err(DrawioError::InvalidEdit(format!(
                    "cell {edge} is not an edge"
                )));
            }
            let before = cell.geometry();
            cell.set_geometry_point("sourcePoint", *source_point)?;
            cell.set_geometry_point("targetPoint", *target_point)?;
            let after = cell.geometry();
            Ok(EditResult {
                changed: before.source_point != after.source_point
                    || before.target_point != after.target_point,
                description: "moved edge endpoint".to_string(),
                created: Vec::new(),
            })
        }
        Edit::SetWaypoints { page, edge, points } => {
            if points.len() > MAX_WAYPOINTS {
                return Err(DrawioError::Limit("too many waypoints".into()));
            }
            let page = touch_page(doc, *page)?;
            let graph = ensure_graph(page);
            let cell = cell_mut(graph, edge)?;
            if !cell.is_edge() {
                return Err(DrawioError::InvalidEdit(format!(
                    "cell {edge} is not an edge"
                )));
            }
            let before = cell.geometry().waypoints;
            if &before == points {
                return Ok(EditResult::unchanged());
            }
            cell.set_waypoints(points)?;
            // Writing geometry waypoints supersedes draw.io's legacy style `points=[[x,y],...]`.
            if !points.is_empty() {
                let style = cell.style();
                if style.has("points") {
                    let mut style = style;
                    style.remove("points");
                    cell.set_style(&style);
                }
            }
            Ok(EditResult {
                changed: true,
                description: "edited waypoints".to_string(),
                created: Vec::new(),
            })
        }
        Edit::AddWaypoint {
            page,
            edge,
            index,
            point,
        } => {
            if !point.0.is_finite() || !point.1.is_finite() {
                return Err(DrawioError::InvalidEdit("waypoint must be finite".into()));
            }
            let page = touch_page(doc, *page)?;
            let graph = ensure_graph(page);
            let cell = cell_mut(graph, edge)?;
            if !cell.is_edge() {
                return Err(DrawioError::InvalidEdit(format!(
                    "cell {edge} is not an edge"
                )));
            }
            let mut points = cell.geometry().waypoints;
            if points.len() >= MAX_WAYPOINTS {
                return Err(DrawioError::Limit("too many waypoints".into()));
            }
            let at = index.unwrap_or(points.len()).min(points.len());
            points.insert(at, *point);
            cell.set_waypoints(&points)?;
            Ok(EditResult {
                changed: true,
                description: "added waypoint".to_string(),
                created: Vec::new(),
            })
        }
        Edit::DeleteWaypoint { page, edge, index } => {
            let page = touch_page(doc, *page)?;
            let graph = ensure_graph(page);
            let cell = cell_mut(graph, edge)?;
            if !cell.is_edge() {
                return Err(DrawioError::InvalidEdit(format!(
                    "cell {edge} is not an edge"
                )));
            }
            let mut points = cell.geometry().waypoints;
            if *index >= points.len() {
                return Err(DrawioError::InvalidEdit(
                    "waypoint index is out of range".into(),
                ));
            }
            points.remove(*index);
            cell.set_waypoints(&points)?;
            Ok(EditResult {
                changed: true,
                description: "deleted waypoint".to_string(),
                created: Vec::new(),
            })
        }
        Edit::ClearWaypoints { page, edge } => {
            let page = touch_page(doc, *page)?;
            let graph = ensure_graph(page);
            let cell = cell_mut(graph, edge)?;
            if !cell.is_edge() {
                return Err(DrawioError::InvalidEdit(format!(
                    "cell {edge} is not an edge"
                )));
            }
            let had_geom = !cell.geometry().waypoints.is_empty();
            let mut style = cell.style();
            let had_style = style.has("points");
            cell.set_waypoints(&[])?;
            if had_style {
                style.remove("points");
                cell.set_style(&style);
            }
            Ok(EditResult {
                changed: had_geom || had_style,
                description: "cleared waypoints".to_string(),
                created: Vec::new(),
            })
        }
        Edit::SetPort {
            page,
            edge,
            end,
            port,
            offset,
        } => {
            let page = touch_page(doc, *page)?;
            let graph = ensure_graph(page);
            let cell = cell_mut(graph, edge)?;
            if !cell.is_edge() {
                return Err(DrawioError::InvalidEdit(format!(
                    "cell {edge} is not an edge"
                )));
            }
            let (xk, yk, dxk, dyk) = match end {
                EdgeEnd::Source => ("exitX", "exitY", "exitDx", "exitDy"),
                EdgeEnd::Target => ("entryX", "entryY", "entryDx", "entryDy"),
            };
            let mut style = cell.style();
            let before = style.raw().to_string();
            match port {
                Some((x, y)) => {
                    if !x.is_finite() || !y.is_finite() {
                        return Err(DrawioError::InvalidEdit("port must be finite".into()));
                    }
                    style.set(xk, &crate::model::format_number(*x)?);
                    style.set(yk, &crate::model::format_number(*y)?);
                    if let Some((dx, dy)) = offset {
                        style.set(dxk, &crate::model::format_number(*dx)?);
                        style.set(dyk, &crate::model::format_number(*dy)?);
                    }
                }
                None => {
                    style.remove(xk);
                    style.remove(yk);
                    style.remove(dxk);
                    style.remove(dyk);
                }
            }
            if style.raw() != before {
                cell.set_style(&style);
            }
            Ok(EditResult {
                changed: style.raw() != before,
                description: "set connection port".to_string(),
                created: Vec::new(),
            })
        }
        Edit::Group { page, ids, id } => {
            if ids.is_empty() {
                return Err(DrawioError::InvalidEdit(
                    "select at least one cell to group".into(),
                ));
            }
            let page_ref = touch_page(doc, *page)?;
            let graph = ensure_graph(page_ref);
            let mut parent: Option<String> = None;
            let mut selected = HashSet::new();
            for cell_id in ids {
                let cell = graph.cell(cell_id).ok_or_else(|| {
                    DrawioError::InvalidEdit(format!("cell {cell_id} does not exist"))
                })?;
                if !cell.is_vertex() {
                    return Err(DrawioError::InvalidEdit(
                        "only vertices can be grouped".into(),
                    ));
                }
                if cell_id.as_str() == "0" || cell.parent() == "0" {
                    return Err(DrawioError::InvalidEdit("layers cannot be grouped".into()));
                }
                match &parent {
                    None => parent = Some(cell.parent().to_string()),
                    Some(existing) if existing != cell.parent() => {
                        return Err(DrawioError::InvalidEdit(
                            "cells in different parents or layers cannot be grouped without moving them first"
                                .into(),
                        ));
                    }
                    _ => {}
                }
                selected.insert(cell_id.clone());
            }
            let parent_id = parent.unwrap_or_default();
            if parent_id.is_empty() {
                return Err(DrawioError::InvalidEdit(
                    "the root cell cannot be grouped".into(),
                ));
            }
            // Reject cycles: a selected cell cannot be an ancestor of another selected cell.
            for cell_id in ids {
                for desc in descendants_of(graph, cell_id) {
                    if selected.contains(&desc) {
                        return Err(DrawioError::InvalidEdit(
                            "grouping these cells would create a parent cycle".into(),
                        ));
                    }
                }
            }
            let mut bounds: Option<Rect> = None;
            let mut old_rects: Vec<(String, Rect)> = Vec::new();
            for cell_id in ids {
                let rect = absolute_rect_of(graph, cell_id).ok_or_else(|| {
                    DrawioError::InvalidEdit(format!("cell {cell_id} has no geometry"))
                })?;
                bounds = Some(match bounds {
                    Some(b) => b.union(&rect),
                    None => rect,
                });
                old_rects.push((cell_id.clone(), rect));
            }
            let bounds = bounds.expect("at least one cell");
            let parent_cell = graph.cell(&parent_id).cloned();
            let parent_origin = parent_cell
                .as_ref()
                .and_then(|c| absolute_rect_of(graph, c.id()))
                .map(|r| (r.x, r.y))
                .unwrap_or((0.0, 0.0));
            let group_id = unique_cell_id(graph, id.as_deref());
            let mut group = Cell::new(&group_id, &parent_id);
            group.set_vertex(true);
            group.set_style_raw("group;");
            group.set_position(bounds.x - parent_origin.0, bounds.y - parent_origin.1)?;
            group.set_size(bounds.width.max(1.0), bounds.height.max(1.0))?;
            let insert_at = ids
                .iter()
                .filter_map(|id| graph.node_position(id))
                .min()
                .unwrap_or(graph.nodes.len());
            for (cell_id, rect) in &old_rects {
                if let Some(cell) = graph.cell_mut(cell_id) {
                    cell.set_parent(&group_id);
                    cell.set_position(rect.x - bounds.x, rect.y - bounds.y)?;
                }
            }
            graph.insert_node(insert_at, RootNode::Cell(group));
            Ok(EditResult {
                changed: true,
                description: format!("grouped {} cell(s)", old_rects.len()),
                created: vec![group_id],
            })
        }
        Edit::Ungroup { page, id } => {
            let page_ref = touch_page(doc, *page)?;
            let graph = ensure_graph(page_ref);
            let group = graph
                .cell(id)
                .ok_or_else(|| DrawioError::InvalidEdit(format!("cell {id} does not exist")))?
                .clone();
            if !group.is_vertex() {
                return Err(DrawioError::InvalidEdit(format!(
                    "cell {id} is not a vertex"
                )));
            }
            let children = descendants_direct(graph, id);
            if children.is_empty() {
                return Err(DrawioError::InvalidEdit(format!(
                    "cell {id} is not a group"
                )));
            }
            let parent_id = group.parent().to_string();
            let parent_origin = graph
                .cell(&parent_id)
                .and_then(|p| absolute_rect_of(graph, p.id()))
                .map(|r| (r.x, r.y))
                .unwrap_or((0.0, 0.0));
            let mut child_rects: Vec<(String, Rect)> = Vec::new();
            for child_id in &children {
                if let Some(rect) = absolute_rect_of(graph, child_id) {
                    child_rects.push((child_id.clone(), rect));
                }
            }
            let group_abs = absolute_rect_of(graph, id);
            let group_value = group.value().to_string();
            let group_position = graph.node_position(id);
            for (child_id, rect) in &child_rects {
                if let Some(child) = graph.cell_mut(child_id) {
                    child.set_parent(&parent_id);
                    child.set_position(rect.x - parent_origin.0, rect.y - parent_origin.1)?;
                }
            }
            if !group_value.is_empty() {
                let label_id = unique_cell_id(graph, None);
                let mut label = Cell::new(&label_id, &parent_id);
                label.set_vertex(true);
                label.set_value(&group_value);
                label.set_style_raw("text;html=1;align=center;verticalAlign=middle;");
                if let Some(rect) = group_abs {
                    label.set_position(rect.x - parent_origin.0, rect.y - parent_origin.1)?;
                    label.set_size(rect.width.max(1.0), rect.height.max(1.0))?;
                } else {
                    label.set_position(0.0, 0.0)?;
                    label.set_size(80.0, 24.0)?;
                }
                if let Some(at) = group_position {
                    graph.insert_node(at, RootNode::Cell(label));
                } else {
                    graph.push_cell(label);
                }
            }
            graph.nodes.retain(|node| match node {
                RootNode::Cell(c) => c.id() != id,
                RootNode::Unknown(_) => true,
            });
            Ok(EditResult {
                changed: true,
                description: format!("ungrouped {id}"),
                created: Vec::new(),
            })
        }
        Edit::Reorder {
            page,
            ids,
            direction,
        } => {
            if ids.is_empty() {
                return Err(DrawioError::InvalidEdit("no cells selected".into()));
            }
            let page_ref = touch_page(doc, *page)?;
            let graph = ensure_graph(page_ref);
            let first = graph
                .cell(&ids[0])
                .ok_or_else(|| DrawioError::InvalidEdit(format!("cell {} does not exist", ids[0])))?
                .clone();
            let parent = first.parent().to_string();
            let selected: HashSet<&str> = ids.iter().map(String::as_str).collect();
            for id in ids {
                let cell = graph
                    .cell(id)
                    .ok_or_else(|| DrawioError::InvalidEdit(format!("cell {id} does not exist")))?;
                if cell.parent() != parent.as_str() {
                    return Err(DrawioError::InvalidEdit(
                        "z-order changes stay within one parent".into(),
                    ));
                }
                if cell.id() == "0" {
                    return Err(DrawioError::InvalidEdit(
                        "the root cell has no z-order sibling".into(),
                    ));
                }
            }
            let slots: Vec<usize> = graph
                .nodes
                .iter()
                .enumerate()
                .filter_map(|(i, node)| match node {
                    RootNode::Cell(c) if c.parent() == parent.as_str() => Some(i),
                    _ => None,
                })
                .collect();
            let mut order: Vec<String> = slots
                .iter()
                .filter_map(|&index| match &graph.nodes[index] {
                    RootNode::Cell(c) => Some(c.id().to_string()),
                    _ => None,
                })
                .collect();
            let before = order.clone();
            match direction {
                ZDirection::Front => {
                    let mut selected_order: Vec<String> = order
                        .iter()
                        .filter(|id| selected.contains(id.as_str()))
                        .cloned()
                        .collect();
                    order.retain(|id| !selected.contains(id.as_str()));
                    order.append(&mut selected_order);
                }
                ZDirection::Back => {
                    let mut selected_order: Vec<String> = order
                        .iter()
                        .filter(|id| selected.contains(id.as_str()))
                        .cloned()
                        .collect();
                    order.retain(|id| !selected.contains(id.as_str()));
                    selected_order.append(&mut order);
                    order = selected_order;
                }
                ZDirection::Forward => {
                    for i in (0..order.len().saturating_sub(1)).rev() {
                        if selected.contains(order[i].as_str())
                            && !selected.contains(order[i + 1].as_str())
                        {
                            order.swap(i, i + 1);
                        }
                    }
                }
                ZDirection::Backward => {
                    for i in 1..order.len() {
                        if selected.contains(order[i].as_str())
                            && !selected.contains(order[i - 1].as_str())
                        {
                            order.swap(i, i - 1);
                        }
                    }
                }
            }
            if order == before {
                return Ok(EditResult::unchanged());
            }
            let cells: HashMap<String, Cell> = graph
                .cells()
                .map(|c| (c.id().to_string(), c.clone()))
                .collect();
            for (slot, id) in slots.iter().zip(order.iter()) {
                if let Some(cell) = cells.get(id) {
                    graph.nodes[*slot] = RootNode::Cell(cell.clone());
                }
            }
            Ok(EditResult {
                changed: true,
                description: "changed z-order".into(),
                created: Vec::new(),
            })
        }
        Edit::AddLayer { page, id, name } => {
            let page_ref = touch_page(doc, *page)?;
            let graph = ensure_graph(page_ref);
            let new_id = unique_cell_id(graph, id.as_deref());
            let label = if name.trim().is_empty() {
                format!("Layer {}", layer_count(graph) + 1)
            } else {
                name.clone()
            };
            let mut layer = Cell::new(&new_id, "0");
            layer.set_attr("value", &label);
            let position = graph
                .nodes
                .iter()
                .rposition(|node| matches!(node, RootNode::Cell(c) if c.parent() == "0"))
                .map(|i| i + 1)
                .unwrap_or(graph.nodes.len());
            graph.insert_node(position, RootNode::Cell(layer));
            Ok(EditResult {
                changed: true,
                description: format!("added layer {label}"),
                created: vec![new_id],
            })
        }
        Edit::RenameLayer { page, layer, name } => {
            let page_ref = touch_page(doc, *page)?;
            let graph = ensure_graph(page_ref);
            let cell = cell_mut(graph, layer)?;
            if cell.parent() != "0" || layer.as_str() == "0" {
                return Err(DrawioError::InvalidEdit(format!(
                    "cell {layer} is not a layer"
                )));
            }
            let changed = cell.value() != name.as_str();
            if changed {
                cell.set_value(name);
            }
            Ok(EditResult {
                changed,
                description: "renamed layer".into(),
                created: Vec::new(),
            })
        }
        Edit::DeleteLayer { page, layer } => {
            let page_ref = touch_page(doc, *page)?;
            let graph = ensure_graph(page_ref);
            let target = graph
                .cell(layer)
                .ok_or_else(|| DrawioError::InvalidEdit(format!("layer {layer} does not exist")))?
                .clone();
            if target.parent() != "0" || layer.as_str() == "0" {
                return Err(DrawioError::InvalidEdit(format!(
                    "cell {layer} is not a layer"
                )));
            }
            if layer_count(graph) <= 1 {
                return Err(DrawioError::InvalidEdit(
                    "the last layer cannot be deleted".into(),
                ));
            }
            let mut remove = HashSet::new();
            remove.insert(layer.clone());
            for cell in graph.cells() {
                if cell.parent() == layer {
                    remove.insert(cell.id().to_string());
                    for desc in descendants_of(graph, cell.id()) {
                        remove.insert(desc);
                    }
                }
            }
            loop {
                let mut added = Vec::new();
                for cell in graph.cells() {
                    if cell.is_edge()
                        && (cell.source().is_some_and(|s| remove.contains(s))
                            || cell.target().is_some_and(|t| remove.contains(t)))
                        && !remove.contains(cell.id())
                    {
                        added.push(cell.id().to_string());
                    }
                }
                if added.is_empty() {
                    break;
                }
                for id in added {
                    for desc in descendants_of(graph, &id) {
                        remove.insert(desc);
                    }
                    remove.insert(id);
                }
            }
            graph.nodes.retain(|node| match node {
                RootNode::Cell(c) => !remove.contains(c.id()),
                RootNode::Unknown(_) => true,
            });
            Ok(EditResult {
                changed: true,
                description: format!("deleted layer {layer}"),
                created: Vec::new(),
            })
        }
        Edit::SetLayerVisible {
            page,
            layer,
            visible,
        } => {
            let page_ref = touch_page(doc, *page)?;
            let graph = ensure_graph(page_ref);
            let cell = cell_mut(graph, layer)?;
            if cell.parent() != "0" || layer.as_str() == "0" {
                return Err(DrawioError::InvalidEdit(format!(
                    "cell {layer} is not a layer"
                )));
            }
            let mut style = cell.style();
            let before = style.raw().to_string();
            if *visible {
                style.remove("visible");
            } else {
                style.set("visible", "0");
            }
            if style.raw() != before {
                cell.set_style(&style);
            }
            Ok(EditResult {
                changed: style.raw() != before,
                description: if *visible {
                    "showed layer".into()
                } else {
                    "hid layer".into()
                },
                created: Vec::new(),
            })
        }
        Edit::MoveToLayer { page, ids, layer } => {
            let page_ref = touch_page(doc, *page)?;
            let graph = ensure_graph(page_ref);
            let target = graph
                .cell(layer)
                .ok_or_else(|| DrawioError::InvalidEdit(format!("layer {layer} does not exist")))?
                .clone();
            if target.parent() != "0" || layer.as_str() == "0" {
                return Err(DrawioError::InvalidEdit(format!(
                    "cell {layer} is not a layer"
                )));
            }
            let mut changed = false;
            for id in ids {
                let cell = cell_mut(graph, id)?;
                if cell.parent() != layer.as_str() {
                    cell.set_parent(layer);
                    changed = true;
                }
            }
            Ok(EditResult {
                changed,
                description: "moved cells to another layer".into(),
                created: Vec::new(),
            })
        }
        Edit::AddPage { id, name, after } => {
            if doc.pages.len() >= crate::limits::MAX_PAGES {
                return Err(DrawioError::Limit("too many pages".into()));
            }
            let page_id = match id {
                Some(id) if !id.is_empty() && !doc.pages.iter().any(|p| p.id() == id.as_str()) => {
                    id.clone()
                }
                _ => unique_page_id(&doc.pages, "page"),
            };
            let page_name = match name {
                Some(name) if !name.is_empty() => unique_page_name(&doc.pages, name),
                _ => unique_default_page_name(&doc.pages),
            };
            let compressed_file = doc.root.attr("compressed").is_some_and(|v| v == "true")
                || (!doc.pages.is_empty()
                    && doc.pages.iter().all(|p| p.form == PageForm::Compressed));
            let mut element = XmlElement::new("diagram");
            element.set_attr("id", &page_id);
            element.set_attr("name", &page_name);
            let graph_doc = crate::xml::parse_xml(&default_graph_xml())?;
            let mut total_cells = 0usize;
            let graph = GraphModel::parse(graph_doc.root.clone(), &mut total_cells)?;
            if compressed_file {
                element.push(crate::xml::XmlNode::Text(crate::codec::encode_page(
                    &graph.to_element().to_xml(),
                )?));
            } else {
                element.push(crate::xml::XmlNode::Element(graph_doc.root.clone()));
            }
            let page = DrawioPage {
                element,
                graph: Some(graph),
                form: if compressed_file {
                    PageForm::Compressed
                } else {
                    PageForm::Plain
                },
                dirty: true,
                raw_span: None,
                root_child_index: None,
            };
            let at = after
                .map(|i| (i + 1).min(doc.pages.len()))
                .unwrap_or(doc.pages.len());
            doc.pages.insert(at, page);
            doc.mark_structural_dirty();
            Ok(EditResult {
                changed: true,
                description: format!("added page {page_name}"),
                created: vec![page_id],
            })
        }
        Edit::RenamePage { page, name } => {
            if *page >= doc.pages.len() {
                return Err(DrawioError::InvalidEdit(format!(
                    "page {page} does not exist"
                )));
            }
            let name = if name.trim().is_empty() {
                format!("Page-{}", *page + 1)
            } else {
                name.clone()
            };
            let changed = doc.pages[*page].name() != name;
            if changed {
                doc.pages[*page].set_name(&name);
                doc.pages[*page].dirty = true;
                doc.revision = doc.revision.wrapping_add(1);
            }
            Ok(EditResult {
                changed,
                description: "renamed page".into(),
                created: Vec::new(),
            })
        }
        Edit::DuplicatePage { page, id, name } => {
            if *page >= doc.pages.len() {
                return Err(DrawioError::InvalidEdit(format!(
                    "page {page} does not exist"
                )));
            }
            if doc.pages.len() >= crate::limits::MAX_PAGES {
                return Err(DrawioError::Limit("too many pages".into()));
            }
            let mut copy = doc.pages[*page].clone();
            let page_id = match id {
                Some(id) if !id.is_empty() && !doc.pages.iter().any(|p| p.id() == id.as_str()) => {
                    id.clone()
                }
                _ => unique_page_id(&doc.pages, "page"),
            };
            let base_name = format!("{} copy", doc.pages[*page].name());
            let page_name = match name {
                Some(name) if !name.is_empty() => unique_page_name(&doc.pages, name),
                _ => unique_page_name(&doc.pages, &base_name),
            };
            copy.set_id(&page_id);
            copy.set_name(&page_name);
            copy.dirty = true;
            copy.raw_span = None;
            copy.root_child_index = None;
            doc.pages.insert(*page + 1, copy);
            doc.mark_structural_dirty();
            Ok(EditResult {
                changed: true,
                description: format!("duplicated page as {page_name}"),
                created: vec![page_id],
            })
        }
        Edit::DeletePage { page } => {
            if *page >= doc.pages.len() {
                return Err(DrawioError::InvalidEdit(format!(
                    "page {page} does not exist"
                )));
            }
            if doc.pages.len() <= 1 {
                return Err(DrawioError::InvalidEdit(
                    "the last page cannot be deleted".into(),
                ));
            }
            let removed_id = doc.pages[*page].id().to_string();
            doc.pages.remove(*page);
            doc.mark_structural_dirty();
            Ok(EditResult {
                changed: true,
                description: format!("deleted page {removed_id}"),
                created: Vec::new(),
            })
        }
    }
}

fn layer_count(graph: &GraphModel) -> usize {
    graph
        .cells()
        .filter(|c| c.parent() == "0" && c.id() != "0")
        .count()
}

fn default_graph_xml() -> String {
    "<mxGraphModel dx=\"0\" dy=\"0\" grid=\"1\" gridSize=\"10\" guides=\"1\" tooltips=\"1\" connect=\"1\" arrows=\"1\" fold=\"1\" page=\"1\" pageScale=\"1\" pageWidth=\"827\" pageHeight=\"1169\" math=\"0\" shadow=\"0\"><root><mxCell id=\"0\"/><mxCell id=\"1\" parent=\"0\"/></root></mxGraphModel>".to_string()
}

fn unique_page_name(pages: &[DrawioPage], wanted: &str) -> String {
    if !pages.iter().any(|p| p.name() == wanted) {
        return wanted.to_string();
    }
    for n in 2..10000u32 {
        let candidate = format!("{wanted} {n}");
        if !pages.iter().any(|p| p.name() == candidate) {
            return candidate;
        }
    }
    wanted.to_string()
}

fn unique_default_page_name(pages: &[DrawioPage]) -> String {
    for n in 1..10000u32 {
        let candidate = format!("Page-{n}");
        if !pages.iter().any(|p| p.name() == candidate) {
            return candidate;
        }
    }
    "Page".to_string()
}

/// All descendants of a cell in document order.
pub fn descendants_of(graph: &GraphModel, id: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut frontier = vec![id.to_string()];
    for _ in 0..MAX_DEPTH {
        if frontier.is_empty() {
            break;
        }
        let mut next = Vec::new();
        for node in &graph.nodes {
            if let RootNode::Cell(c) = node
                && frontier.iter().any(|p| p == c.parent())
                && !out.contains(&c.id().to_string())
            {
                out.push(c.id().to_string());
                next.push(c.id().to_string());
            }
        }
        frontier = next;
    }
    out
}

fn descendants_direct(graph: &GraphModel, id: &str) -> Vec<String> {
    graph
        .cells()
        .filter(|c| c.parent() == id)
        .map(|c| c.id().to_string())
        .collect()
}

/// True when any ancestor of the cell is hidden, collapsed or on a hidden layer.
pub fn is_cell_hidden(graph: &GraphModel, cell: &Cell) -> bool {
    let mut current = Some(cell);
    for _ in 0..MAX_DEPTH {
        let Some(c) = current else {
            return false;
        };
        let style = c.style();
        if style.get("visible") == Some("0") {
            return true;
        }
        let parent = c.parent();
        if parent.is_empty() {
            return false;
        }
        let Some(parent_cell) = graph.cell(parent) else {
            return false;
        };
        if parent_cell.attr("collapsed") == Some("1") {
            return true;
        }
        current = Some(parent_cell);
    }
    false
}

/// Hit-test the topmost visible cell at a page point, preferring edges within `tolerance`
/// when `prefer_edges` is set (the caller can decide based on selection/tool).
pub fn hit_test(doc: &DrawioDocument, page: usize, point: Point, tolerance: f64) -> Option<String> {
    hit_test_filtered(doc, page, point, tolerance, true)
}

pub fn hit_test_vertices(doc: &DrawioDocument, page: usize, point: Point) -> Option<String> {
    hit_test_filtered(doc, page, point, 0.0, false)
}

/// The page-space rectangle a vertex is hit-tested and marquee-selected by. Edge-label cells
/// (children of an edge) follow the renderer's anchor along the route, with their stored size or
/// a text-sized fallback; groups and containers use their own absolute bounds.
fn vertex_hit_rect(graph: &GraphModel, cell: &Cell) -> Option<Rect> {
    if let Some(parent) = graph.cell(cell.parent())
        && parent.is_edge()
    {
        let geom = cell.geometry();
        let route = route_edge(graph, parent);
        if route.points.len() < 2 {
            return absolute_rect_of(graph, cell.id());
        }
        let anchor = child_label_anchor(graph, cell, parent);
        let width = if geom.width > 0.0 {
            geom.width
        } else {
            ((cell.value().chars().count() as f64) * 7.0 + 16.0).max(40.0)
        };
        let height = if geom.height > 0.0 { geom.height } else { 16.0 };
        return Some(Rect::new(
            anchor.0 - width / 2.0,
            anchor.1 - height / 2.0,
            width,
            height,
        ));
    }
    absolute_rect_of(graph, cell.id())
}

fn hit_test_filtered(
    doc: &DrawioDocument,
    page_index: usize,
    point: Point,
    tolerance: f64,
    edges: bool,
) -> Option<String> {
    let page = doc.page(page_index)?;
    let graph = page.graph.as_ref()?;
    let cells: Vec<&Cell> = graph.cells().collect();
    let mut group_hit: Option<String> = None;
    let mut edge_hit: Option<String> = None;
    let mut border_hit: Option<String> = None;
    for cell in cells.iter().rev() {
        if is_cell_hidden(graph, cell) {
            continue;
        }
        if cell.is_edge() {
            if !edges {
                continue;
            }
            let route = route_edge(graph, cell);
            if edge_hit.is_none()
                && distance_to_polyline(&route.points, point) <= tolerance.max(4.0)
            {
                edge_hit = Some(cell.id().to_string());
            }
            continue;
        }
        if !cell.is_vertex() {
            continue;
        }
        let style = cell.style();
        let shape = crate::shape::resolve_shape(&style);
        // A group or container is selected only in its own empty area, after any child shape.
        if matches!(shape, crate::shape::ShapeKind::Group) {
            if group_hit.is_none()
                && let Some(rect) = absolute_rect_of(graph, cell.id())
                && rect.contains(point)
            {
                group_hit = Some(cell.id().to_string());
            }
            continue;
        }
        if let Some(rect) = vertex_hit_rect(graph, cell)
            && rect.contains(point)
        {
            let strictly_inside = point.0 > rect.x
                && point.0 < rect.right()
                && point.1 > rect.y
                && point.1 < rect.bottom();
            if strictly_inside {
                return Some(cell.id().to_string());
            }
            if border_hit.is_none() {
                border_hit = Some(cell.id().to_string());
            }
        }
    }
    edge_hit.or(border_hit).or(group_hit)
}

/// Select every visible vertex whose rectangle intersects `rect`.
pub fn select_in_rect(doc: &DrawioDocument, page_index: usize, rect: Rect) -> Vec<String> {
    let Some(page) = doc.page(page_index) else {
        return Vec::new();
    };
    let Some(graph) = page.graph.as_ref() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for cell in graph.cells() {
        if is_cell_hidden(graph, cell) {
            continue;
        }
        if cell.is_vertex() {
            if let Some(cell_rect) = vertex_hit_rect(graph, cell)
                && cell_rect.intersects(&rect)
            {
                out.push(cell.id().to_string());
            }
        } else if cell.is_edge() {
            let route = route_edge(graph, cell);
            if route.points.iter().any(|p| rect.contains(*p))
                || route
                    .points
                    .windows(2)
                    .any(|w| segment_intersects_rect(w[0], w[1], &rect))
            {
                out.push(cell.id().to_string());
            }
        }
    }
    out
}

fn segment_intersects_rect(a: Point, b: Point, rect: &Rect) -> bool {
    let min_x = a.0.min(b.0);
    let max_x = a.0.max(b.0);
    let min_y = a.1.min(b.1);
    let max_y = a.1.max(b.1);
    max_x >= rect.x
        && min_x <= rect.right()
        && max_y >= rect.y
        && min_y <= rect.bottom()
        && rect.intersects(&Rect {
            x: min_x,
            y: min_y,
            width: max_x - min_x,
            height: max_y - min_y,
        })
}

/// Union of the absolute bounds of every selected vertex/edge.
pub fn selection_bounds(doc: &DrawioDocument, page_index: usize, ids: &[String]) -> Option<Rect> {
    let page = doc.page(page_index)?;
    let graph = page.graph.as_ref()?;
    let mut out: Option<Rect> = None;
    for id in ids {
        let Some(cell) = graph.cell(id) else {
            continue;
        };
        let rect = if cell.is_edge() {
            let route = route_edge(graph, cell);
            let mut bounds: Option<Rect> = None;
            for (x, y) in route.points {
                let r = Rect::new(x, y, 0.0, 0.0);
                bounds = Some(match bounds {
                    Some(b) => b.union(&r),
                    None => r,
                });
            }
            bounds?
        } else {
            absolute_rect_of(graph, id)?
        };
        out = Some(match out {
            Some(current) => current.union(&rect),
            None => rect,
        });
    }
    out
}

/// Convert an absolute page rectangle to stored parent-relative geometry for a cell.
pub fn parent_relative_rect(
    doc: &DrawioDocument,
    page_index: usize,
    id: &str,
    absolute: Rect,
) -> Option<Rect> {
    let page = doc.page(page_index)?;
    let graph = page.graph.as_ref()?;
    let cell = graph.cell(id)?;
    let origin = graph
        .cell(cell.parent())
        .and_then(|p| absolute_rect_of(graph, p.id()))
        .map(|r| (r.x, r.y))
        .unwrap_or((0.0, 0.0));
    Some(Rect {
        x: absolute.x - origin.0,
        y: absolute.y - origin.1,
        width: absolute.width,
        height: absolute.height,
    })
}

/// Draw order of visible cells on a page (used by tests and the renderer's hit testing order).
pub fn visible_cell_ids(doc: &DrawioDocument, page: usize) -> Vec<String> {
    let Some(page) = doc.page(page) else {
        return Vec::new();
    };
    let Some(graph) = page.graph.as_ref() else {
        return Vec::new();
    };
    graph
        .cells()
        .filter(|c| (c.is_vertex() || c.is_edge()) && !is_cell_hidden(graph, c))
        .map(|c| c.id().to_string())
        .collect()
}

/// Apply a style property change to one cell without creating history (helper for the UI).
pub fn set_style_property(
    doc: &mut DrawioDocument,
    page: usize,
    id: &str,
    key: &str,
    value: Option<&str>,
) -> Result<()> {
    apply_edit(
        doc,
        &Edit::SetStyle {
            page,
            ids: vec![id.to_string()],
            key: key.to_string(),
            value: value.map(str::to_string),
        },
    )?;
    Ok(())
}

/// Set a cell's stored geometry relative to its parent.
pub fn set_cell_geometry(
    doc: &mut DrawioDocument,
    page: usize,
    id: &str,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<()> {
    apply_edit(
        doc,
        &Edit::SetCellGeometry {
            page,
            id: id.to_string(),
            x,
            y,
            width,
            height,
        },
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DrawioDocument;

    fn doc() -> DrawioDocument {
        let xml = r##"<mxfile><diagram id="p1" name="Page-1"><mxGraphModel><root>
            <mxCell id="0"/><mxCell id="1" parent="0"/>
            <mxCell id="g" value="G" style="swimlane;" vertex="1" parent="1"><mxGeometry x="100" y="50" width="200" height="100" as="geometry"/></mxCell>
            <mxCell id="a" value="A" vertex="1" parent="1"><mxGeometry x="10" y="20" width="40" height="30" as="geometry"/></mxCell>
            <mxCell id="b" value="B" vertex="1" parent="1"><mxGeometry x="100" y="20" width="40" height="30" as="geometry"/></mxCell>
            <mxCell id="e" edge="1" source="a" target="b" parent="1" style="edgeStyle=orthogonalEdgeStyle;"><mxGeometry relative="1" as="geometry"/></mxCell>
            <UserObject label="Meta" id="w"><mxCell vertex="1" parent="1" style="rounded=1;"><mxGeometry x="200" y="200" width="60" height="40" as="geometry"/></mxCell></UserObject>
        </root></mxGraphModel></diagram></mxfile>"##;
        DrawioDocument::parse(xml.as_bytes()).expect("parses")
    }

    #[test]
    fn move_resize_and_history_undo_restore_geometry() {
        let mut doc = doc();
        let mut history = History::new();
        history
            .apply(
                &mut doc,
                &Edit::MoveCells {
                    page: 0,
                    ids: vec!["a".into()],
                    dx: 20.0,
                    dy: 10.0,
                },
            )
            .unwrap();
        let graph = doc.page(0).unwrap().graph.as_ref().unwrap();
        assert_eq!(
            (
                graph.cell("a").unwrap().geometry().x,
                graph.cell("a").unwrap().geometry().y
            ),
            (30.0, 30.0)
        );
        // A no-op edit takes no step.
        history
            .apply(
                &mut doc,
                &Edit::MoveCells {
                    page: 0,
                    ids: vec!["a".into()],
                    dx: 0.0,
                    dy: 0.0,
                },
            )
            .unwrap();
        assert_eq!(history.undo_len(), 1);
        history.undo(&mut doc).unwrap();
        let graph = doc.page(0).unwrap().graph.as_ref().unwrap();
        assert_eq!(graph.cell("a").unwrap().geometry().x, 10.0);
        history.redo(&mut doc).unwrap();
        let graph = doc.page(0).unwrap().graph.as_ref().unwrap();
        assert_eq!(graph.cell("a").unwrap().geometry().x, 30.0);
    }

    #[test]
    fn group_and_ungroup_preserve_children_and_edges() {
        let mut doc = doc();
        let mut history = History::new();
        history
            .apply(
                &mut doc,
                &Edit::Group {
                    page: 0,
                    ids: vec!["a".into(), "b".into()],
                    id: None,
                },
            )
            .unwrap();
        let graph = doc.page(0).unwrap().graph.as_ref().unwrap();
        let group = graph
            .cells()
            .find(|c| c.style_raw().contains("group"))
            .unwrap();
        assert_eq!(graph.cell("a").unwrap().parent(), group.id());
        assert_eq!(graph.cell("e").unwrap().source(), Some("a"));
        let group_id = group.id().to_string();
        history
            .apply(
                &mut doc,
                &Edit::Ungroup {
                    page: 0,
                    id: group_id,
                },
            )
            .unwrap();
        let graph = doc.page(0).unwrap().graph.as_ref().unwrap();
        assert_eq!(graph.cell("a").unwrap().parent(), "1");
        assert_eq!(graph.cell("e").unwrap().target(), Some("b"));
    }

    #[test]
    fn zorder_layer_pages_waypoints_and_ports_round_trip() {
        let mut doc = doc();
        let mut history = History::new();
        history
            .apply(
                &mut doc,
                &Edit::Reorder {
                    page: 0,
                    ids: vec!["a".into()],
                    direction: ZDirection::Front,
                },
            )
            .unwrap();
        history
            .apply(
                &mut doc,
                &Edit::SetWaypoints {
                    page: 0,
                    edge: "e".into(),
                    points: vec![(50.0, 20.0), (70.0, 60.0)],
                },
            )
            .unwrap();
        let xml = doc.serialize().unwrap();
        assert!(xml.contains("<Array as=\"points\">"), "{xml}");
        assert!(xml.contains("mxPoint"), "{xml}");
        history
            .apply(
                &mut doc,
                &Edit::ClearWaypoints {
                    page: 0,
                    edge: "e".into(),
                },
            )
            .unwrap();
        let xml = doc.serialize().unwrap();
        assert!(!xml.contains("as=\"points\""), "{xml}");
        history
            .apply(
                &mut doc,
                &Edit::AddPage {
                    id: None,
                    name: Some("Second".into()),
                    after: Some(0),
                },
            )
            .unwrap();
        assert_eq!(doc.pages.len(), 2);
        assert_eq!(doc.pages[1].name(), "Second");
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.pages.len(), 1);
        history.redo(&mut doc).unwrap();
        assert_eq!(doc.pages.len(), 2);
        let result = apply_edit(&mut doc, &Edit::DeletePage { page: 0 }).unwrap();
        assert!(result.changed);
        assert_eq!(doc.pages.len(), 1);
        assert!(apply_edit(&mut doc, &Edit::DeletePage { page: 0 }).is_err());
    }

    #[test]
    fn hit_testing_selection_and_unknown_metadata_survive() {
        let mut doc = doc();
        assert_eq!(hit_test(&doc, 0, (20.0, 30.0), 4.0).as_deref(), Some("a"));
        assert_eq!(hit_test(&doc, 0, (50.0, 35.0), 5.0).as_deref(), Some("e"));
        let selected = select_in_rect(&doc, 0, Rect::new(0.0, 0.0, 150.0, 60.0));
        assert!(selected.contains(&"a".to_string()));
        assert!(selected.contains(&"b".to_string()));
        let mut history = History::new();
        history
            .apply(
                &mut doc,
                &Edit::SetStyle {
                    page: 0,
                    ids: vec!["w".into()],
                    key: "fillColor".into(),
                    value: Some("#ff0000".into()),
                },
            )
            .unwrap();
        let xml = doc.serialize().unwrap();
        assert!(xml.contains("UserObject"), "{xml}");
        assert!(xml.contains("label=\"Meta\""), "{xml}");
        assert!(xml.contains("fillColor=#ff0000"), "{xml}");
    }
}
