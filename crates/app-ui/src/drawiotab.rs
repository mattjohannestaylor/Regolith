//! Pure per-tab state for the native draw.io editor (no GPUI).
//!
//! The GPUI view owns pixels; this module owns the parsed document, saved baseline, disk bytes,
//! conflict-aware save plan, selection, viewport, open editor state and bounded undo history.
//! Keeping it plain Rust lets the save/conflict/dirty rules be tested without a window.
//!
//! licence: AGPL-3.0-or-later (D102, D369).

use regolith_markdown_diagram_view::to_png;
use regolith_markdown_drawio::model::{absolute_rect_of, parent_origin};
use regolith_markdown_drawio::routing::edge_waypoints as edge_waypoints_of;
use regolith_markdown_drawio::{
    DrawioDocument, DrawioError, Edit, EditResult, FileKind, Geometry, History, LayerInfo,
    PageRender, Point, Rect, Selection, ShapeKind, format_number, hit_test_vertices, layer_of,
    layers_of, render_page, resolve_shape, route_edge, select_in_rect, selection_bounds,
};
use regolith_markdown_vault_core::VaultPath;

use crate::inline_diagram::InlineDiagramTarget;

/// Why a draw.io save cannot or can proceed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DrawioSavePlan {
    /// A pathless document is never written over an unrelated file. A new document's explicit
    /// Save creates a file first and binds the tab to it.
    NoFile,
    /// The parsed document equals the saved baseline: nothing to write.
    Clean,
    /// Write these exact bytes to the tab's path through the session's atomic save path.
    Write(Vec<u8>),
    /// The file on disk changed or cannot be read/parsed: refuse, keep the tab dirty and its
    /// edits intact.
    Conflict(String),
}

/// Pan and zoom of one tab: `screen = page * scale + pan`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DrawioViewport {
    pub pan_x: f32,
    pub pan_y: f32,
    pub scale: f32,
    pub fitted: bool,
}

pub const DRAWIO_ZOOM_MIN: f32 = 0.1;
pub const DRAWIO_ZOOM_MAX: f32 = 8.0;

impl Default for DrawioViewport {
    fn default() -> Self {
        DrawioViewport {
            pan_x: 0.0,
            pan_y: 0.0,
            scale: 1.0,
            fitted: false,
        }
    }
}

impl DrawioViewport {
    pub fn page_to_screen(&self, x: f64, y: f64) -> (f32, f32) {
        (
            (x as f32) * self.scale + self.pan_x,
            (y as f32) * self.scale + self.pan_y,
        )
    }

    pub fn screen_to_page(&self, x: f32, y: f32) -> (f64, f64) {
        let scale = if self.scale.abs() < 0.0001 {
            1.0
        } else {
            self.scale
        };
        (
            ((x - self.pan_x) / scale) as f64,
            ((y - self.pan_y) / scale) as f64,
        )
    }

    pub fn pan_by(&mut self, dx: f32, dy: f32) {
        if dx.is_finite() && dy.is_finite() {
            self.pan_x += dx;
            self.pan_y += dy;
        }
    }

    pub fn zoom_at(&mut self, factor: f32, screen_x: f32, screen_y: f32) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let next = (self.scale * factor).clamp(DRAWIO_ZOOM_MIN, DRAWIO_ZOOM_MAX);
        if (next - self.scale).abs() < 1e-6 {
            return;
        }
        let (page_x, page_y) = self.screen_to_page(screen_x, screen_y);
        self.scale = next;
        self.pan_x = screen_x - (page_x as f32) * self.scale;
        self.pan_y = screen_y - (page_y as f32) * self.scale;
    }

    pub fn fit(&mut self, content: Rect, view_width: f32, view_height: f32) {
        if view_width <= 0.0 || view_height <= 0.0 || !content.width.is_finite() {
            return;
        }
        let scale_x = view_width / (content.width.max(1.0) as f32 + 24.0);
        let scale_y = view_height / (content.height.max(1.0) as f32 + 24.0);
        self.scale = scale_x.min(scale_y).clamp(DRAWIO_ZOOM_MIN, DRAWIO_ZOOM_MAX);
        let cx = content.x + content.width / 2.0;
        let cy = content.y + content.height / 2.0;
        self.pan_x = view_width / 2.0 - (cx as f32) * self.scale;
        self.pan_y = view_height / 2.0 - (cy as f32) * self.scale;
        self.fitted = true;
    }
}

/// Which stored geometry field an inspector editor changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawioGeometryField {
    X,
    Y,
    Width,
    Height,
}

impl DrawioGeometryField {
    pub fn label_key(self) -> &'static str {
        match self {
            DrawioGeometryField::X => "drawio.geom_x",
            DrawioGeometryField::Y => "drawio.geom_y",
            DrawioGeometryField::Width => "drawio.geom_width",
            DrawioGeometryField::Height => "drawio.geom_height",
        }
    }
}

/// What the tab's inline editor currently edits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DrawioEditorKind {
    Label {
        ids: Vec<String>,
        html: bool,
    },
    StyleRaw {
        ids: Vec<String>,
    },
    PageName {
        page: usize,
    },
    LayerName {
        layer: String,
    },
    Geometry {
        id: String,
        field: DrawioGeometryField,
    },
    StyleProperty {
        ids: Vec<String>,
        key: String,
    },
}

/// The kind of cell shown by the structured inspector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawioCellKind {
    Vertex,
    Edge,
    EdgeLabel,
    Group,
    Layer,
    Root,
}

impl DrawioCellKind {
    pub fn label_key(self) -> &'static str {
        match self {
            DrawioCellKind::Vertex => "drawio.kind_vertex",
            DrawioCellKind::Edge => "drawio.kind_edge",
            DrawioCellKind::EdgeLabel => "drawio.kind_edge_label",
            DrawioCellKind::Group => "drawio.kind_group",
            DrawioCellKind::Layer => "drawio.kind_layer",
            DrawioCellKind::Root => "drawio.kind_root",
        }
    }
}

/// One layer row of the layers panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawioLayer {
    pub id: String,
    pub name: String,
    pub visible: bool,
    pub active: bool,
}

/// Structured fields of one selected cell, independent of GPUI.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawioInspector {
    pub id: String,
    pub kind: DrawioCellKind,
    pub parent: String,
    pub layer: Option<String>,
    pub layer_name: Option<String>,
    pub absolute: Option<Rect>,
    pub geometry: Geometry,
    pub label: String,
    pub html: bool,
    pub style_raw: String,
    pub source: Option<String>,
    pub target: Option<String>,
    pub route: Vec<Point>,
    pub waypoints: Vec<Point>,
    pub exit: Option<Point>,
    pub entry: Option<Point>,
    pub metadata: Vec<(String, String)>,
}

/// An open inline editor and its draft text. An explicit save commits it first; an automatic
/// save leaves it open and uncommitted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawioEditor {
    pub kind: DrawioEditorKind,
    pub draft: String,
}

/// The native draw.io tab model.
#[derive(Clone, Debug)]
pub struct DrawioTab {
    pub path: Option<VaultPath>,
    /// The inline note fence this tab edits, when it was opened from a diagram card.
    pub inline: Option<InlineDiagramTarget>,
    pub doc: DrawioDocument,
    /// Semantic fingerprint of the saved baseline, used for dirty/conflict checks.
    saved_fingerprint: String,
    /// Bytes read from or written to disk, when the tab is path-backed.
    pub on_disk: Option<Vec<u8>>,
    pub page: usize,
    pub selection: Selection,
    pub active_layer: Option<String>,
    pub selected_waypoint: Option<usize>,
    pub viewport: DrawioViewport,
    pub history: History,
    pub message: String,
    pub error: Option<String>,
    pub open_editor: Option<DrawioEditor>,
    pub last_save_failed: Option<String>,
    pub revision: u64,
}

fn cell_hidden(
    graph: &regolith_markdown_drawio::GraphModel,
    cell: &regolith_markdown_drawio::Cell,
) -> bool {
    use regolith_markdown_drawio::ops::is_cell_hidden;
    is_cell_hidden(graph, cell)
}

impl DrawioTab {
    /// Build a tab from an already-parsed document and its optional path. A fresh pathless
    /// document has no on-disk baseline.
    pub fn new(path: Option<VaultPath>, doc: DrawioDocument) -> Self {
        let saved_fingerprint = doc.semantic_fingerprint();
        let on_disk = if path.is_some() {
            doc.serialize().ok().map(String::into_bytes)
        } else {
            None
        };
        DrawioTab {
            path,
            inline: None,
            doc,
            saved_fingerprint,
            on_disk,
            page: 0,
            selection: Selection::default(),
            active_layer: None,
            selected_waypoint: None,
            viewport: DrawioViewport::default(),
            history: History::new(),
            message: "draw.io ready".to_string(),
            error: None,
            open_editor: None,
            last_save_failed: None,
            revision: 0,
        }
    }

    /// Parse bytes and open a path-backed tab. A damaged file is refused before any tab exists.
    pub fn from_bytes(path: VaultPath, bytes: &[u8]) -> Result<Self, DrawioError> {
        let doc = DrawioDocument::parse(bytes)?;
        let mut tab = DrawioTab::new(Some(path), doc);
        tab.on_disk = Some(bytes.to_vec());
        Ok(tab)
    }

    /// A new pathless document with one empty page.
    pub fn new_blank() -> Self {
        let xml = minimal_drawio_xml();
        let doc = DrawioDocument::parse(xml.as_bytes()).expect("built-in minimal document parses");
        DrawioTab::new(None, doc)
    }

    /// True when the parsed document differs from the saved baseline. Formatting, compression
    /// and byte layout do not count as edits.
    pub fn is_dirty(&self) -> bool {
        self.doc.semantic_fingerprint() != self.saved_fingerprint
    }

    pub fn kind(&self) -> FileKind {
        self.doc.kind()
    }

    /// Serialize the current document in its original format and file kind.
    pub fn serialize(&self) -> Result<Vec<u8>, DrawioError> {
        Ok(self.doc.serialize()?.into_bytes())
    }

    /// Decide whether and what to write, given the bytes currently on disk (or why they could
    /// not be read). Mirrors `CanvasTab::save_plan`.
    pub fn save_plan(&self, disk: Option<Result<Vec<u8>, String>>) -> DrawioSavePlan {
        if self.path.is_none() {
            return DrawioSavePlan::NoFile;
        }
        if !self.is_dirty() {
            return DrawioSavePlan::Clean;
        }
        match disk {
            None => DrawioSavePlan::Conflict("the draw.io file could not be read".to_string()),
            Some(Err(reason)) => DrawioSavePlan::Conflict(reason),
            Some(Ok(bytes)) => match DrawioDocument::parse(&bytes) {
                Ok(disk_doc) => {
                    if disk_doc.semantic_fingerprint() == self.saved_fingerprint {
                        match self.serialize() {
                            Ok(bytes) => DrawioSavePlan::Write(bytes),
                            Err(error) => DrawioSavePlan::Conflict(error.to_string()),
                        }
                    } else {
                        DrawioSavePlan::Conflict("the draw.io file changed on disk".to_string())
                    }
                }
                Err(error) => DrawioSavePlan::Conflict(format!(
                    "the file on disk is not a readable draw.io document ({error})"
                )),
            },
        }
    }

    /// Record a successful save (serialized bytes and the document snapshot at that moment).
    pub fn mark_saved(&mut self, written: &[u8]) {
        self.saved_fingerprint = self.doc.semantic_fingerprint();
        self.on_disk = Some(written.to_vec());
        self.last_save_failed = None;
        self.message = "Saved".to_string();
        self.error = None;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn mark_save_failed(&mut self, reason: impl Into<String>) {
        let reason = reason.into();
        self.last_save_failed = Some(reason.clone());
        self.error = Some(reason);
        self.message = "Save failed".to_string();
        self.revision = self.revision.wrapping_add(1);
    }

    /// Update the path when the open file is renamed or moved in the vault.
    pub fn sync_path(&mut self, new_path: VaultPath) {
        self.path = Some(new_path);
    }

    /// Explicit Save on a pathless document binds the tab to a newly chosen collision-free name.
    pub fn bind_new_path(&mut self, path: VaultPath) {
        self.path = Some(path);
    }

    /// Run one edit as a single history step. The active page selection is pruned after deletes.
    pub fn apply(&mut self, edit: &Edit) -> Result<EditResult, DrawioError> {
        let result = self.history.apply(&mut self.doc, edit)?;
        if result.changed {
            self.message = result.description.clone();
            self.error = None;
            self.prune_selection();
            self.revision = self.revision.wrapping_add(1);
        }
        Ok(result)
    }

    pub fn undo(&mut self) -> Option<String> {
        let description = self.history.undo(&mut self.doc)?;
        self.message = format!("Undid {description}");
        self.prune_selection();
        self.revision = self.revision.wrapping_add(1);
        Some(description)
    }

    pub fn redo(&mut self) -> Option<String> {
        let description = self.history.redo(&mut self.doc)?;
        self.message = format!("Redid {description}");
        self.prune_selection();
        self.revision = self.revision.wrapping_add(1);
        Some(description)
    }

    pub fn prune_selection(&mut self) {
        let valid: Vec<String> = self
            .doc
            .pages
            .get(self.page)
            .and_then(|p| p.graph.as_ref())
            .map(|g| {
                self.selection
                    .ids
                    .iter()
                    .filter(|id| g.cell(id).is_some())
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        self.selection.set(valid);
        if let Some(layer) = self.active_layer.clone() {
            let exists = self
                .doc
                .page(self.page)
                .and_then(|p| p.graph.as_ref())
                .is_some_and(|graph| {
                    graph
                        .cell(&layer)
                        .is_some_and(|cell| cell.id() != "0" && cell.parent() == "0")
                });
            if !exists {
                self.active_layer = None;
            }
        }
        self.selected_waypoint = None;
    }

    /// View-only page switch; never dirties the document or pushes history.
    pub fn set_page(&mut self, page: usize) {
        if page < self.doc.pages.len() {
            self.page = page;
            self.selection.clear();
            self.active_layer = None;
            self.selected_waypoint = None;
            self.viewport = DrawioViewport::default();
            self.revision = self.revision.wrapping_add(1);
        }
    }

    pub fn page_count(&self) -> usize {
        self.doc.pages.len()
    }

    /// Layers of the active page in draw order, marking the active layer.
    pub fn layers(&self) -> Vec<DrawioLayer> {
        let Some(graph) = self.doc.page(self.page).and_then(|p| p.graph.as_ref()) else {
            return Vec::new();
        };
        let active = self.active_layer_id();
        layers_of(graph)
            .into_iter()
            .map(|LayerInfo { id, name, visible }| {
                let is_active = active.as_deref() == Some(id.as_str());
                DrawioLayer {
                    id,
                    name,
                    visible,
                    active: is_active,
                }
            })
            .collect()
    }

    /// The active layer for new cells, falling back to the first layer of the page.
    pub fn active_layer_id(&self) -> Option<String> {
        let graph = self.doc.page(self.page)?.graph.as_ref()?;
        if let Some(id) = &self.active_layer
            && graph
                .cell(id)
                .is_some_and(|cell| cell.id() != "0" && cell.parent() == "0")
        {
            return Some(id.clone());
        }
        layers_of(graph).into_iter().next().map(|layer| layer.id)
    }

    pub fn set_active_layer(&mut self, id: &str) -> bool {
        let ok = self
            .doc
            .page(self.page)
            .and_then(|p| p.graph.as_ref())
            .and_then(|graph| graph.cell(id))
            .is_some_and(|cell| cell.id() != "0" && cell.parent() == "0");
        if ok {
            self.active_layer = Some(id.to_string());
            self.revision = self.revision.wrapping_add(1);
        }
        ok
    }

    /// The top-level layer that owns a cell (the cell itself for a layer).
    pub fn layer_of_cell(&self, id: &str) -> Option<String> {
        let graph = self.doc.page(self.page)?.graph.as_ref()?;
        layer_of(graph, id)
    }

    /// Add a layer and make it the active layer.
    pub fn add_layer(&mut self, name: &str) -> Result<EditResult, DrawioError> {
        let page = self.page;
        let edit = Edit::AddLayer {
            page,
            id: None,
            name: name.to_string(),
        };
        let result = self.apply(&edit)?;
        if let Some(id) = result.created.first() {
            self.active_layer = Some(id.clone());
        }
        Ok(result)
    }

    pub fn move_selection_to_active_layer(&mut self) -> Result<EditResult, DrawioError> {
        let ids = self.selection.ids.clone();
        if ids.is_empty() {
            return Err(DrawioError::InvalidEdit("nothing is selected".into()));
        }
        let layer = self
            .active_layer_id()
            .ok_or_else(|| DrawioError::InvalidEdit("the page has no layer".into()))?;
        let page = self.page;
        self.apply(&Edit::MoveToLayer { page, ids, layer })
    }

    /// The first selected edge, if any.
    pub fn selected_edge(&self) -> Option<String> {
        let graph = self.doc.page(self.page)?.graph.as_ref()?;
        self.selection.ids.iter().find_map(|id| {
            graph
                .cell(id)
                .filter(|cell| cell.is_edge())
                .map(|cell| cell.id().to_string())
        })
    }

    /// Duplicate the active page, switch to the copy and return the edit result.
    pub fn duplicate_page(&mut self) -> Result<EditResult, DrawioError> {
        let page = self.page;
        let edit = Edit::DuplicatePage {
            page,
            id: None,
            name: None,
        };
        let result = self.apply(&edit)?;
        if result.changed {
            let next = (page + 1).min(self.page_count().saturating_sub(1));
            self.set_page(next);
        }
        Ok(result)
    }

    /// Inspect the first selected cell (the focus of the structured inspector).
    pub fn inspector(&self) -> Option<DrawioInspector> {
        let id = self.selection.ids.first()?;
        self.inspect_cell(id)
    }

    /// Structured fields of one cell on the active page.
    pub fn inspect_cell(&self, id: &str) -> Option<DrawioInspector> {
        let graph = self.doc.page(self.page)?.graph.as_ref()?;
        let cell = graph.cell(id)?;
        let style = cell.style();
        let shape = resolve_shape(&style);
        let parent_cell = graph.cell(cell.parent());
        let kind = if cell.id() == "0" {
            DrawioCellKind::Root
        } else if cell.is_edge() {
            DrawioCellKind::Edge
        } else if cell.parent() == "0" {
            DrawioCellKind::Layer
        } else if parent_cell.is_some_and(|parent| parent.is_edge()) {
            DrawioCellKind::EdgeLabel
        } else if matches!(shape, ShapeKind::Group) {
            DrawioCellKind::Group
        } else {
            DrawioCellKind::Vertex
        };
        let layer = layer_of(graph, cell.id());
        let layer_name = layer.as_ref().and_then(|layer_id| {
            graph.cell(layer_id).map(|layer_cell| {
                if layer_cell.value().is_empty() {
                    layer_cell.id().to_string()
                } else {
                    layer_cell.value().to_string()
                }
            })
        });
        let route = if cell.is_edge() {
            route_edge(graph, cell).points
        } else {
            Vec::new()
        };
        let waypoints = if cell.is_edge() {
            edge_waypoints_of(graph, cell)
        } else {
            Vec::new()
        };
        let parse_port = |x_key: &str, y_key: &str| -> Option<Point> {
            let x = style.get(x_key)?.trim().parse::<f64>().ok()?;
            let y = style.get(y_key)?.trim().parse::<f64>().ok()?;
            (x.is_finite() && y.is_finite()).then_some((x, y))
        };
        let metadata: Vec<(String, String)> = if cell.is_wrapper() {
            cell.element
                .attrs
                .iter()
                .filter(|attr| attr.0 != "id" && attr.0 != "label")
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        Some(DrawioInspector {
            id: cell.id().to_string(),
            kind,
            parent: cell.parent().to_string(),
            layer,
            layer_name,
            absolute: absolute_rect_of(graph, cell.id()),
            geometry: cell.geometry(),
            label: cell.value().to_string(),
            html: style.is_on("html"),
            style_raw: cell.style_raw().to_string(),
            source: cell.source().map(str::to_string),
            target: cell.target().map(str::to_string),
            route,
            waypoints,
            exit: parse_port("exitX", "exitY"),
            entry: parse_port("entryX", "entryY"),
            metadata,
        })
    }

    /// The waypoints of an edge in page coordinates.
    pub fn edge_waypoints(&self, edge: &str) -> Vec<Point> {
        let Some(graph) = self.doc.page(self.page).and_then(|p| p.graph.as_ref()) else {
            return Vec::new();
        };
        graph
            .cell(edge)
            .filter(|cell| cell.is_edge())
            .map(|cell| edge_waypoints_of(graph, cell))
            .unwrap_or_default()
    }

    /// The parent origin that stored edge geometry is relative to, in page coordinates.
    pub fn edge_parent_origin(&self, edge: &str) -> Option<Point> {
        let graph = self.doc.page(self.page)?.graph.as_ref()?;
        let cell = graph.cell(edge)?;
        Some(parent_origin(graph, cell))
    }

    /// Replace an edge's waypoints from page coordinates (converted to stored parent coordinates).
    pub fn set_edge_waypoints_page(
        &mut self,
        edge: &str,
        points: Vec<Point>,
    ) -> Result<EditResult, DrawioError> {
        let (ox, oy) = self
            .edge_parent_origin(edge)
            .ok_or_else(|| DrawioError::InvalidEdit(format!("cell {edge} does not exist")))?;
        let local = points.into_iter().map(|(x, y)| (x - ox, y - oy)).collect();
        let page = self.page;
        self.apply(&Edit::SetWaypoints {
            page,
            edge: edge.to_string(),
            points: local,
        })
    }

    /// Add a waypoint to an edge from a page point.
    pub fn add_waypoint_page(
        &mut self,
        edge: &str,
        index: Option<usize>,
        point: Point,
    ) -> Result<EditResult, DrawioError> {
        let (ox, oy) = self
            .edge_parent_origin(edge)
            .ok_or_else(|| DrawioError::InvalidEdit(format!("cell {edge} does not exist")))?;
        let page = self.page;
        self.apply(&Edit::AddWaypoint {
            page,
            edge: edge.to_string(),
            index,
            point: (point.0 - ox, point.1 - oy),
        })
    }

    pub fn delete_waypoint(&mut self, edge: &str, index: usize) -> Result<EditResult, DrawioError> {
        let page = self.page;
        self.apply(&Edit::DeleteWaypoint {
            page,
            edge: edge.to_string(),
            index,
        })
    }

    pub fn clear_waypoints(&mut self, edge: &str) -> Result<EditResult, DrawioError> {
        let page = self.page;
        self.apply(&Edit::ClearWaypoints {
            page,
            edge: edge.to_string(),
        })
    }

    /// The topmost visible vertex at a page point (the target of a connection-handle drag).
    pub fn vertex_at(&self, point: Point) -> Option<String> {
        hit_test_vertices(&self.doc, self.page, point)
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// Bounding box of the active page's visible vertices and edge routes, in page coordinates.
    pub fn content_bounds(&self) -> Option<Rect> {
        let page = self.doc.page(self.page)?;
        let graph = page.graph.as_ref()?;
        let mut out: Option<Rect> = None;
        for cell in graph.cells() {
            if cell_hidden(graph, cell) {
                continue;
            }
            let Some(rect) = (if cell.is_edge() {
                let route = route_edge(graph, cell);
                let mut bounds: Option<Rect> = None;
                for (x, y) in route.points {
                    let r = Rect::new(x, y, 0.0, 0.0);
                    bounds = Some(match bounds {
                        Some(b) => b.union(&r),
                        None => r,
                    });
                }
                bounds
            } else if cell.is_vertex() {
                regolith_markdown_drawio::model::absolute_rect_of(graph, cell.id())
            } else {
                None
            }) else {
                continue;
            };
            out = Some(match out {
                Some(current) => current.union(&rect),
                None => rect,
            });
        }
        out
    }

    /// Fit the active page into a measured board surface.
    pub fn fit_to_window(&mut self, width: f32, height: f32) {
        let bounds = self
            .content_bounds()
            .unwrap_or(Rect::new(0.0, 0.0, 900.0, 600.0));
        self.viewport.fit(bounds, width, height);
        self.revision = self.revision.wrapping_add(1);
    }

    /// Step the zoom about a point in board-local screen pixels.
    pub fn zoom_step(&mut self, factor: f32, x: f32, y: f32) {
        self.viewport.zoom_at(factor, x, y);
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn render_page(&self) -> Result<PageRender, DrawioError> {
        render_page(&self.doc, self.page)
    }

    pub fn render_svg(&self) -> Result<String, DrawioError> {
        Ok(self.render_page()?.svg)
    }

    /// Rasterise the active page to PNG at the requested size through the existing resvg path.
    pub fn render_png(&self, width: u32, height: u32) -> Result<Vec<u8>, DrawioError> {
        let svg = self.render_svg()?;
        to_png(&svg, width, height).map_err(|e| DrawioError::Render(e.to_string()))
    }

    /// Hit-test the active page in page coordinates.
    pub fn hit_test(&self, point: (f64, f64), tolerance: f64) -> Option<String> {
        regolith_markdown_drawio::hit_test(&self.doc, self.page, point, tolerance)
    }

    pub fn select_at(&mut self, point: (f64, f64), tolerance: f64, toggle: bool) -> Option<String> {
        let hit = self.hit_test(point, tolerance);
        if let Some(id) = &hit {
            if toggle {
                self.selection.toggle(id);
            } else {
                self.selection.select_one(id.clone());
            }
        } else if !toggle {
            self.selection.clear();
        }
        self.selected_waypoint = None;
        hit
    }

    pub fn marquee(&mut self, rect: Rect, additive: bool) {
        let found = select_in_rect(&self.doc, self.page, rect);
        if additive {
            for id in found {
                if !self.selection.contains(&id) {
                    self.selection.ids.push(id);
                }
            }
        } else {
            self.selection.set(found);
        }
        self.selected_waypoint = None;
    }

    pub fn selection_bounds(&self) -> Option<Rect> {
        selection_bounds(&self.doc, self.page, &self.selection.ids)
    }

    /// The route points of an edge on the active page (for the selection overlay).
    pub fn edge_route(&self, id: &str) -> Option<Vec<(f64, f64)>> {
        let page = self.doc.page(self.page)?;
        let graph = page.graph.as_ref()?;
        let cell = graph.cell(id)?;
        if !cell.is_edge() {
            return None;
        }
        Some(route_edge(graph, cell).points)
    }

    /// Open an inline label/style/page-name editor without changing the document.
    pub fn open_label_editor(&mut self, ids: Vec<String>, html: bool) {
        let draft = ids
            .first()
            .and_then(|id| {
                self.doc
                    .page(self.page)?
                    .graph
                    .as_ref()?
                    .cell(id)
                    .map(|c| c.value().to_string())
            })
            .unwrap_or_default();
        self.open_editor = Some(DrawioEditor {
            kind: DrawioEditorKind::Label { ids, html },
            draft,
        });
    }

    pub fn open_style_editor(&mut self, ids: Vec<String>) {
        let draft = ids
            .first()
            .and_then(|id| {
                self.doc
                    .page(self.page)?
                    .graph
                    .as_ref()?
                    .cell(id)
                    .map(|c| c.style_raw().to_string())
            })
            .unwrap_or_default();
        self.open_editor = Some(DrawioEditor {
            kind: DrawioEditorKind::StyleRaw { ids },
            draft,
        });
    }

    pub fn open_page_name_editor(&mut self, page: usize) {
        let draft = self
            .doc
            .page(page)
            .map(|p| p.name().to_string())
            .unwrap_or_default();
        self.open_editor = Some(DrawioEditor {
            kind: DrawioEditorKind::PageName { page },
            draft,
        });
    }

    pub fn open_layer_name_editor(&mut self, layer: &str) {
        let draft = self
            .doc
            .page(self.page)
            .and_then(|p| p.graph.as_ref())
            .and_then(|graph| graph.cell(layer))
            .map(|cell| cell.value().to_string())
            .unwrap_or_default();
        self.open_editor = Some(DrawioEditor {
            kind: DrawioEditorKind::LayerName {
                layer: layer.to_string(),
            },
            draft,
        });
    }

    pub fn open_geometry_editor(&mut self, id: &str, field: DrawioGeometryField) {
        let value = self
            .doc
            .page(self.page)
            .and_then(|p| p.graph.as_ref())
            .and_then(|graph| graph.cell(id))
            .map(|cell| {
                let geometry = cell.geometry();
                match field {
                    DrawioGeometryField::X => geometry.x,
                    DrawioGeometryField::Y => geometry.y,
                    DrawioGeometryField::Width => geometry.width,
                    DrawioGeometryField::Height => geometry.height,
                }
            });
        let draft = value
            .and_then(|value| format_number(value).ok())
            .unwrap_or_default();
        self.open_editor = Some(DrawioEditor {
            kind: DrawioEditorKind::Geometry {
                id: id.to_string(),
                field,
            },
            draft,
        });
    }

    pub fn open_style_property_editor(&mut self, ids: Vec<String>, key: &str) {
        let draft = ids
            .first()
            .and_then(|id| {
                self.doc
                    .page(self.page)?
                    .graph
                    .as_ref()?
                    .cell(id)
                    .map(|cell| cell.style().get(key).unwrap_or("").to_string())
            })
            .unwrap_or_default();
        self.open_editor = Some(DrawioEditor {
            kind: DrawioEditorKind::StyleProperty {
                ids,
                key: key.to_string(),
            },
            draft,
        });
    }

    /// Commit the open editor as one undoable edit. Empty/unchanged text is a no-op.
    pub fn commit_editor(&mut self) -> Result<bool, DrawioError> {
        let Some(editor) = self.open_editor.take() else {
            return Ok(false);
        };
        let DrawioEditor { kind, draft } = editor;
        let edit = match kind {
            DrawioEditorKind::Label { ids, .. } => Edit::SetLabel {
                page: self.page,
                ids,
                value: draft,
            },
            DrawioEditorKind::StyleRaw { ids } => Edit::SetStyleRaw {
                page: self.page,
                ids,
                raw: draft,
            },
            DrawioEditorKind::PageName { page } => Edit::RenamePage { page, name: draft },
            DrawioEditorKind::LayerName { layer } => {
                if draft.trim().is_empty() {
                    return Ok(false);
                }
                Edit::RenameLayer {
                    page: self.page,
                    layer,
                    name: draft,
                }
            }
            DrawioEditorKind::StyleProperty { ids, key } => Edit::SetStyle {
                page: self.page,
                ids,
                key,
                value: {
                    let trimmed = draft.trim();
                    if trimmed.is_empty() {
                        None
                    } else {
                        Some(trimmed.to_string())
                    }
                },
            },
            DrawioEditorKind::Geometry { id, field } => {
                let value: f64 = draft.trim().parse().map_err(|_| {
                    DrawioError::InvalidEdit("geometry value is not a number".into())
                })?;
                if !value.is_finite() {
                    return Err(DrawioError::InvalidEdit(
                        "geometry value must be finite".into(),
                    ));
                }
                let current = self
                    .doc
                    .page(self.page)
                    .and_then(|p| p.graph.as_ref())
                    .and_then(|graph| graph.cell(&id))
                    .ok_or_else(|| DrawioError::InvalidEdit(format!("cell {id} does not exist")))?
                    .geometry();
                let (mut x, mut y, mut width, mut height) =
                    (current.x, current.y, current.width, current.height);
                match field {
                    DrawioGeometryField::X => x = value,
                    DrawioGeometryField::Y => y = value,
                    DrawioGeometryField::Width => width = value,
                    DrawioGeometryField::Height => height = value,
                }
                if matches!(
                    field,
                    DrawioGeometryField::Width | DrawioGeometryField::Height
                ) {
                    Edit::ResizeCell {
                        page: self.page,
                        id,
                        x,
                        y,
                        width,
                        height,
                    }
                } else {
                    Edit::SetCellGeometry {
                        page: self.page,
                        id,
                        x,
                        y,
                        width,
                        height,
                    }
                }
            }
        };
        let result = self.apply(&edit)?;
        Ok(result.changed)
    }

    pub fn cancel_editor(&mut self) {
        self.open_editor = None;
    }

    /// An explicit/manual save commits an open text editor first; an automatic save does not.
    pub fn prepare_explicit_save(&mut self) -> Result<(), DrawioError> {
        if self.open_editor.is_some() {
            self.commit_editor()?;
        }
        Ok(())
    }
}

/// The placeholder text for the draw.io inline editor's text box, in the window's catalog.
pub fn drawio_input_placeholder(kind: &DrawioEditorKind, msg: impl Fn(&str) -> String) -> String {
    match kind {
        DrawioEditorKind::Label { html, .. } => {
            if *html {
                msg("drawio.placeholder_html")
            } else {
                msg("drawio.placeholder_label")
            }
        }
        DrawioEditorKind::StyleRaw { .. } => msg("drawio.placeholder_style"),
        DrawioEditorKind::PageName { .. } => msg("drawio.placeholder_page"),
        DrawioEditorKind::LayerName { .. } => msg("drawio.placeholder_layer"),
        DrawioEditorKind::Geometry { .. } => msg("drawio.placeholder_value"),
        DrawioEditorKind::StyleProperty { .. } => msg("drawio.placeholder_property"),
    }
}

/// A minimal valid `<mxfile>` with one page, used for a new pathless drawing.
pub fn minimal_drawio_xml() -> &'static str {
    "<mxfile host=\"regolith\"><diagram id=\"page-1\" name=\"Page-1\"><mxGraphModel dx=\"0\" dy=\"0\" grid=\"1\" gridSize=\"10\" guides=\"1\" tooltips=\"1\" connect=\"1\" arrows=\"1\" fold=\"1\" page=\"1\" pageScale=\"1\" pageWidth=\"827\" pageHeight=\"1169\" math=\"0\" shadow=\"0\"><root><mxCell id=\"0\"/><mxCell id=\"1\" parent=\"0\"/></root></mxGraphModel></diagram></mxfile>"
}

/// The collision-free `.drawio` name for a new drawing at the vault root: `diagram.drawio`,
/// then `diagram-2.drawio`, `diagram-3.drawio` and so on.
pub fn collision_free_drawio_name(exists: impl Fn(&str) -> bool) -> String {
    let first = "diagram.drawio".to_string();
    if !exists(&first) {
        return first;
    }
    for n in 2..100_000u32 {
        let candidate = format!("diagram-{n}.drawio");
        if !exists(&candidate) {
            return candidate;
        }
    }
    "diagram-new.drawio".to_string()
}

/// The collision-free export name beside a source file, never overwriting an existing file.
pub fn collision_free_export_name(
    stem: &str,
    extension: &str,
    exists: impl Fn(&str) -> bool,
) -> String {
    let first = format!("{stem}.{extension}");
    if !exists(&first) {
        return first;
    }
    for n in 2..100_000u32 {
        let candidate = format!("{stem}-{n}.{extension}");
        if !exists(&candidate) {
            return candidate;
        }
    }
    format!("{stem}-new.{extension}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab() -> DrawioTab {
        let path = VaultPath::new("drawings/flow.drawio").unwrap();
        let doc = DrawioDocument::parse(minimal_drawio_xml().as_bytes()).unwrap();
        DrawioTab::new(Some(path), doc)
    }

    #[test]
    fn dirty_follows_parsed_document_and_undo_clears_it() {
        let mut tab = tab();
        assert!(!tab.is_dirty());
        tab.apply(&Edit::AddVertex {
            page: 0,
            id: Some("a".into()),
            parent: None,
            style: "rounded=1;".into(),
            value: "A".into(),
            rect: Rect::new(10.0, 10.0, 40.0, 20.0),
        })
        .unwrap();
        assert!(tab.is_dirty());
        tab.undo().unwrap();
        assert!(!tab.is_dirty(), "undo back to saved clears the dot");
        tab.redo().unwrap();
        assert!(tab.is_dirty());
    }

    #[test]
    fn save_plan_detects_conflicts_and_equivalent_reformatting() {
        let mut tab = tab();
        // Clean with no changes.
        assert_eq!(tab.save_plan(None), DrawioSavePlan::Clean);
        tab.apply(&Edit::AddVertex {
            page: 0,
            id: Some("a".into()),
            parent: None,
            style: "rounded=1;".into(),
            value: "A".into(),
            rect: Rect::new(10.0, 10.0, 40.0, 20.0),
        })
        .unwrap();
        let baseline = tab.on_disk.clone().expect("baseline bytes");
        // Equivalent formatting on disk is safe to write.
        let reformatted = format!(
            "\n<!-- external formatting -->{}",
            String::from_utf8(baseline.clone()).unwrap()
        );
        assert!(matches!(
            tab.save_plan(Some(Ok(reformatted.into_bytes()))),
            DrawioSavePlan::Write(_)
        ));
        // Changed document on disk conflicts.
        let changed = String::from_utf8(baseline.clone()).unwrap().replace(
            "<root>",
            "<root><mxCell id=\"99\" value=\"other\" vertex=\"1\" parent=\"1\"/>",
        );
        match tab.save_plan(Some(Ok(changed.into_bytes()))) {
            DrawioSavePlan::Conflict(reason) => assert!(reason.contains("changed")),
            other => panic!("expected conflict, got {other:?}"),
        }
        // Unreadable/damaged disk conflicts.
        assert!(matches!(
            tab.save_plan(Some(Ok(b"not xml".to_vec()))),
            DrawioSavePlan::Conflict(_)
        ));
        assert!(matches!(
            tab.save_plan(Some(Err("denied".into()))),
            DrawioSavePlan::Conflict(_)
        ));
        assert!(matches!(tab.save_plan(None), DrawioSavePlan::Conflict(_)));
        assert!(tab.is_dirty(), "refused save keeps the tab dirty");
        // Pathless documents refuse writing.
        let mut blank = DrawioTab::new_blank();
        assert_eq!(blank.save_plan(None), DrawioSavePlan::NoFile);
        assert!(blank.path.is_none());
        blank.bind_new_path(VaultPath::new("diagram.drawio").unwrap());
        assert!(matches!(
            blank.save_plan(Some(Ok(minimal_drawio_xml().as_bytes().to_vec()))),
            DrawioSavePlan::Clean | DrawioSavePlan::Write(_)
        ));
    }

    #[test]
    fn new_file_and_export_names_never_collide_and_rename_updates_path() {
        assert_eq!(collision_free_drawio_name(|_| false), "diagram.drawio");
        assert_eq!(
            collision_free_drawio_name(|n| n == "diagram.drawio"),
            "diagram-2.drawio"
        );
        assert_eq!(
            collision_free_drawio_name(|n| n == "diagram.drawio" || n == "diagram-2.drawio"),
            "diagram-3.drawio"
        );
        assert_eq!(
            collision_free_export_name("flow", "svg", |n| n == "flow.svg"),
            "flow-2.svg"
        );
        let mut tab = tab();
        tab.sync_path(VaultPath::new("drawings/renamed.drawio").unwrap());
        assert_eq!(
            tab.path.as_ref().unwrap().as_str(),
            "drawings/renamed.drawio"
        );
    }

    #[test]
    fn explicit_save_commits_open_editor_but_autosave_does_not() {
        let mut tab = tab();
        tab.apply(&Edit::AddVertex {
            page: 0,
            id: Some("a".into()),
            parent: None,
            style: "rounded=1;".into(),
            value: "Old".into(),
            rect: Rect::new(10.0, 10.0, 40.0, 20.0),
        })
        .unwrap();
        let saved_bytes = tab.serialize().unwrap();
        tab.mark_saved(&saved_bytes);
        assert!(!tab.is_dirty());
        tab.open_label_editor(vec!["a".into()], false);
        tab.open_editor.as_mut().unwrap().draft = "New".into();
        // Automatic save does not commit the box.
        assert!(!tab.is_dirty());
        tab.prepare_explicit_save().unwrap();
        assert!(tab.is_dirty());
        let graph = tab.doc.page(0).unwrap().graph.as_ref().unwrap();
        assert_eq!(graph.cell("a").unwrap().value(), "New");
    }

    #[test]
    fn pages_viewport_and_failed_save_state() {
        let mut tab = tab();
        tab.apply(&Edit::AddPage {
            id: Some("p2".into()),
            name: Some("Two".into()),
            after: Some(0),
        })
        .unwrap();
        assert_eq!(tab.page_count(), 2);
        let before_dirty = tab.is_dirty();
        tab.set_page(1);
        assert_eq!(tab.page, 1);
        assert_eq!(
            tab.is_dirty(),
            before_dirty,
            "page switch is view state only"
        );
        tab.viewport.zoom_at(2.0, 100.0, 100.0);
        assert!(tab.viewport.scale > 1.0);
        let (x, y) = tab.viewport.page_to_screen(10.0, 20.0);
        let (px, py) = tab.viewport.screen_to_page(x, y);
        assert!((px - 10.0).abs() < 0.01 && (py - 20.0).abs() < 0.01);
        tab.mark_save_failed("disk full");
        assert_eq!(tab.last_save_failed.as_deref(), Some("disk full"));
        assert!(tab.is_dirty());
        let png = tab.render_png(160, 90).expect("renders active page");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    }
}
