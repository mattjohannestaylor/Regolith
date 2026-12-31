//! Per-tab state for the native diagram views (D151, D163, D164).
//!
//! The GPUI view in `window.rs` owns the pixels; this module owns the document: which kind of file is
//! open, its source text, the last parse/export result, per-tab undo/redo history and a status line.
//! Keeping the state plain Rust means the source-sync, history and export rules can be tested without
//! opening a window.
//!
//! Licence: AGPL-3.0-or-later (D102, D369).

use std::fmt;

use regolith_markdown_diagram_view::{DiagramError, detect, to_png, to_svg};
use regolith_markdown_mermaid_editor::{
    ApplyResult, Diagram, DiagramCapabilities, Edit, EditorError, FormSpec, Point, ThemeKind,
    apply_edit, parse, render_svg,
};

use crate::inline_diagram::InlineDiagramTarget;

/// Which native diagram view a tab shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagramDoc {
    /// Mermaid source, edited visually with two-way source sync (D164).
    Mermaid,
    /// An Excalidraw scene (D161, D165).
    Excalidraw,
    /// A draw.io SVG or raw XML file (D163).
    Drawio,
}

impl DiagramDoc {
    /// The short label used in the tab title and the status line.
    pub fn label(self) -> &'static str {
        match self {
            DiagramDoc::Mermaid => "Mermaid",
            DiagramDoc::Excalidraw => "Excalidraw",
            DiagramDoc::Drawio => "draw.io",
        }
    }
}

/// Why an operation could not be completed, as a plain message the window can show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagramStatus(pub String);

impl fmt::Display for DiagramStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One snapshot on the per-tab undo/redo stack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryEntry {
    pub source: String,
    pub selected: Option<String>,
    pub description: String,
}

/// The per-tab undo/redo history with a small cap and source-typing coalescing.
#[derive(Clone, Debug)]
pub struct EditHistory {
    past: Vec<HistoryEntry>,
    future: Vec<HistoryEntry>,
    typing_base: Option<HistoryEntry>,
    limit: usize,
}

impl Default for EditHistory {
    fn default() -> Self {
        Self {
            past: Vec::new(),
            future: Vec::new(),
            typing_base: None,
            limit: 100,
        }
    }
}

impl EditHistory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    pub fn past_len(&self) -> usize {
        self.past.len()
    }

    pub fn future_len(&self) -> usize {
        self.future.len()
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty() || self.typing_base.is_some()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    fn push_past(&mut self, entry: HistoryEntry) {
        if self.past.len() >= self.limit {
            let drop = self.past.len() + 1 - self.limit;
            self.past.drain(0..drop);
        }
        self.past.push(entry);
    }

    pub fn record_edit(&mut self, entry: HistoryEntry) {
        self.typing_base = None;
        self.future.clear();
        self.push_past(entry);
    }

    pub fn begin_typing(&mut self, base: HistoryEntry) {
        if self.typing_base.is_none() {
            self.typing_base = Some(base);
        }
    }

    /// Commit an active source typing burst as one undo step if anything changed.
    pub fn commit_typing(&mut self, current_source: &str, current_selected: Option<&str>) {
        if let Some(base) = self.typing_base.take()
            && (base.source != current_source || base.selected.as_deref() != current_selected)
        {
            self.future.clear();
            self.push_past(base);
        }
    }

    pub fn typing_in_progress(&self) -> bool {
        self.typing_base.is_some()
    }

    pub fn undo(&mut self, current: HistoryEntry) -> Option<HistoryEntry> {
        let entry = self.past.pop()?;
        self.future.push(current);
        Some(entry)
    }

    pub fn redo(&mut self, current: HistoryEntry) -> Option<HistoryEntry> {
        let entry = self.future.pop()?;
        self.push_past(current);
        Some(entry)
    }

    pub fn restore_typing_base(&mut self, current: HistoryEntry) -> Option<HistoryEntry> {
        let base = self.typing_base.take()?;
        self.future.clear();
        self.future.push(current);
        Some(base)
    }
}

/// Form panel state kept with the tab (the values being edited before Apply).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FormState {
    pub target: Option<String>,
    pub values: Vec<(String, String)>,
    pub field_key: Option<String>,
}

/// State kept with a diagram tab while it is open, and stashed with the tab when another one is
/// active. The source text is authoritative: every visual edit is converted into a source edit by
/// the model, and editing the source reparses the diagram.
#[derive(Clone, Debug)]
pub struct DiagramState {
    pub doc: DiagramDoc,
    /// The source of truth: Mermaid text, Excalidraw JSON or draw.io XML/SVG.
    pub source: String,
    /// The vault file this document was opened from, when there is one (D179 audit). Save writes back
    /// here instead of overwriting an unrelated file at a fixed name.
    pub path: Option<String>,
    /// The inline note fence this tab edits, when it was opened from a diagram card.
    pub inline: Option<InlineDiagramTarget>,
    /// The file's bytes when it was last read or written, to notice a change made outside (D7).
    pub on_disk: Option<Vec<u8>>,
    /// The source as it was opened or last saved, to know whether closing would lose work (D23).
    pub kept: String,
    /// The most recent status message for the status bar.
    pub message: String,
    /// The id of the item picked on the canvas or list, used by the property editors.
    pub selected: Option<String>,
    /// The last valid parsed diagram, kept for the stale preview while the source is invalid.
    pub parsed: Option<Diagram>,
    /// The parse error of the current source, when it does not parse.
    pub parse_error: Option<EditorError>,
    /// Per-tab undo/redo history shared by source typing and visual/form edits.
    pub history: EditHistory,
    /// Whether the source box is shown for this tab.
    pub source_open: bool,
    /// The form currently open for the selected item, if any.
    pub form: Option<FormState>,
}

impl DiagramState {
    /// Whether the drawing differs from what was opened or last saved.
    pub fn unsaved(&self) -> bool {
        use regolith_markdown_diagram_view::excalidraw_content;
        self.source != self.kept
            && (self.doc != DiagramDoc::Excalidraw
                || excalidraw_content(&self.source) != excalidraw_content(&self.kept))
    }

    /// The file extension of the source.
    pub fn extension(&self) -> &'static str {
        match self.doc {
            DiagramDoc::Mermaid => "mermaid",
            DiagramDoc::Excalidraw => "excalidraw",
            DiagramDoc::Drawio => "drawio",
        }
    }

    /// Open a new diagram document. An empty Mermaid document starts with a minimal valid graph so
    /// the canvas and the property editors have something to act on.
    pub fn new(doc: DiagramDoc, source: String) -> Self {
        let source = if doc == DiagramDoc::Mermaid && source.trim().is_empty() {
            "flowchart TD\n  A[Start] --> B[End]".to_string()
        } else {
            source
        };
        let (parsed, parse_error) = if doc == DiagramDoc::Mermaid {
            match parse(&source) {
                Ok(diagram) => (Some(diagram), None),
                Err(error) => (None, Some(error)),
            }
        } else {
            (None, None)
        };
        let message = match &parse_error {
            Some(error) => format!("source invalid: {error}"),
            None => format!("{} ready", doc.label()),
        };
        Self {
            doc,
            kept: source.clone(),
            source,
            path: None,
            inline: None,
            on_disk: None,
            message,
            selected: None,
            parsed,
            parse_error,
            history: EditHistory::default(),
            source_open: false,
            form: None,
        }
    }

    /// Parse the current Mermaid source into the inspectable model.
    pub fn diagram(&self) -> Result<Diagram, EditorError> {
        if self.doc != DiagramDoc::Mermaid {
            return Err(EditorError::unsupported(
                "visual node editing is only available for Mermaid diagrams",
            ));
        }
        parse(&self.source)
    }

    /// The last valid parsed diagram used for preview and commands.
    pub fn parsed(&self) -> Option<&Diagram> {
        self.parsed.as_ref()
    }

    /// The current source parse error, if any.
    pub fn parse_error(&self) -> Option<&EditorError> {
        self.parse_error.as_ref()
    }

    /// Whether the current source does not parse (the last valid preview is stale).
    pub fn source_invalid(&self) -> bool {
        self.doc == DiagramDoc::Mermaid && self.parse_error.is_some()
    }

    /// Whether a stale preview is being shown while the source is invalid.
    pub fn stale_preview(&self) -> bool {
        self.source_invalid() && self.parsed.is_some()
    }

    /// Revalidate the current source after a source or history change.
    fn refresh_parse(&mut self) {
        if self.doc != DiagramDoc::Mermaid {
            return;
        }
        match parse(&self.source) {
            Ok(diagram) => {
                self.parsed = Some(diagram);
                self.parse_error = None;
                if let Some(selected) = self.selected.clone()
                    && !self
                        .parsed
                        .as_ref()
                        .is_some_and(|parsed| parsed.has_selection_key(&selected))
                {
                    self.selected = None;
                }
            }
            Err(error) => {
                self.parse_error = Some(error);
            }
        }
    }

    /// Draw the document as an SVG string. Mermaid goes through the renderer; Excalidraw and draw.io
    /// go through the pure-Rust viewer. Neither path uses a browser or a JavaScript engine.
    pub fn svg(&self) -> Result<String, DiagramStatus> {
        match self.doc {
            DiagramDoc::Mermaid => {
                if self.source_invalid() {
                    return Err(DiagramStatus(
                        "source invalid: fix the source before exporting".to_string(),
                    ));
                }
                render_svg(&self.source, ThemeKind::Modern)
                    .map_err(|e| DiagramStatus(e.to_string()))
            }
            DiagramDoc::Excalidraw | DiagramDoc::Drawio => {
                let file = if self.doc == DiagramDoc::Excalidraw {
                    "scene.excalidraw"
                } else {
                    "diagram.drawio"
                };
                let diagram = detect(file, self.source.as_bytes())
                    .map_err(|e| DiagramStatus(e.to_string()))?;
                to_svg(&diagram).map_err(|e| DiagramStatus(e.to_string()))
            }
        }
    }

    /// Rasterise the current SVG at a given size, through the viewer's existing resvg path.
    pub fn png(&self, width: u32, height: u32) -> Result<Vec<u8>, DiagramStatus> {
        let svg = self.svg()?;
        to_png(&svg, width, height).map_err(|e: DiagramError| DiagramStatus(e.to_string()))
    }

    fn snapshot(&self, description: &str) -> HistoryEntry {
        HistoryEntry {
            source: self.source.clone(),
            selected: self.selected.clone(),
            description: description.to_string(),
        }
    }

    /// Finish a source typing burst, if one is in progress, as one undo step.
    pub fn commit_typing(&mut self) {
        self.history
            .commit_typing(&self.source, self.selected.as_deref());
    }

    /// Change the selection, ending any source typing burst and updating the form panel.
    pub fn set_selection(&mut self, selected: Option<String>) {
        self.commit_typing();
        self.selected = selected;
        self.form = None;
    }

    /// Apply a visual edit, replacing the source with the model's minimal byte-preserving edit. The
    /// returned description is suitable for the status bar and the app log. Refused while the
    /// source is invalid so a visual edit can never silently replace the user's broken text.
    pub fn apply(&mut self, edit: &Edit) -> Result<String, DiagramStatus> {
        if self.doc != DiagramDoc::Mermaid {
            return Err(DiagramStatus(
                "visual node editing is only available for Mermaid diagrams".to_string(),
            ));
        }
        if let Some(error) = &self.parse_error {
            return Err(DiagramStatus(format!(
                "fix the source before editing: {error}"
            )));
        }
        self.commit_typing();
        let before = self.snapshot("edit");
        let result: ApplyResult = apply_edit(&self.source, edit)
            .map_err(|e: EditorError| DiagramStatus(e.to_string()))?;
        let description = result.description.clone();
        self.history.record_edit(HistoryEntry {
            description: description.clone(),
            ..before
        });
        self.source = result.source;
        self.message = description.clone();
        self.form = None;
        self.refresh_parse();
        if let Some(error) = &self.parse_error {
            // apply_edit verified the result; this is defensive for a renderer behaviour change.
            self.message = error.to_string();
            return Err(DiagramStatus(self.message.clone()));
        }
        Ok(description)
    }

    /// Apply the current form values for the selected key through the model's form conversion.
    pub fn apply_form(
        &mut self,
        key: &str,
        values: &[(String, String)],
    ) -> Result<String, DiagramStatus> {
        if self.source_invalid() {
            return Err(DiagramStatus(format!(
                "fix the source before editing: {}",
                self.parse_error
                    .as_ref()
                    .map(ToString::to_string)
                    .unwrap_or_default()
            )));
        }
        let parsed = self
            .parsed
            .as_ref()
            .ok_or_else(|| DiagramStatus("no parsed diagram is available".to_string()))?;
        let edit = parsed
            .form_edit(key, values)
            .map_err(|e| DiagramStatus(e.to_string()))?;
        self.apply(&edit)
    }

    /// The generic form description for a selection key, if the model has one.
    pub fn selection_form(&self, key: &str) -> Option<FormSpec> {
        self.parsed.as_ref()?.selection_form(key)
    }

    /// Replace the source from the text box and report whether it still parses. This is the source
    /// side of two-way sync: a valid source is drawn immediately, an invalid one keeps the last
    /// drawing and shows the diagnostic. A burst of typing is one undo step until a boundary.
    pub fn set_source(&mut self, source: String) -> Result<(), DiagramStatus> {
        if source == self.source {
            return if self.parse_error.is_none() {
                Ok(())
            } else {
                Err(DiagramStatus(self.message.clone()))
            };
        }
        if self.doc == DiagramDoc::Mermaid {
            let base = self.snapshot("edit source");
            self.history.begin_typing(base);
        }
        self.source = source;
        if self.doc != DiagramDoc::Mermaid {
            self.message = format!("{} source updated", self.doc.label());
            return Ok(());
        }
        match parse(&self.source) {
            Ok(diagram) => {
                self.parsed = Some(diagram);
                self.parse_error = None;
                if let Some(selected) = self.selected.clone()
                    && !self
                        .parsed
                        .as_ref()
                        .is_some_and(|parsed| parsed.has_selection_key(&selected))
                {
                    self.selected = None;
                }
                self.message = format!("{} source updated", self.doc.label());
                Ok(())
            }
            Err(e) => {
                // Keep the last valid `parsed` for the stale preview; keep the typed source exactly.
                self.parse_error = Some(e.clone());
                self.message = format!("source invalid: {e}");
                Err(DiagramStatus(self.message.clone()))
            }
        }
    }

    /// Undo the last per-tab source or visual edit. Returns the undone description.
    pub fn undo(&mut self) -> Option<String> {
        if self.history.typing_in_progress() {
            let current = self.snapshot("edit source");
            self.history
                .commit_typing(&self.source, self.selected.as_deref());
            if let Some(base) = self.history.restore_typing_base(current.clone()) {
                let _ = base;
            }
            // The normal undo below pops the just-committed typing base.
        }
        let current = self.snapshot("edit");
        let entry = self.history.undo(current)?;
        self.restore_entry(&entry);
        self.message = "undo diagram edit".to_string();
        Some(entry.description)
    }

    /// Redo the last undone per-tab edit. Returns the redone description.
    pub fn redo(&mut self) -> Option<String> {
        self.commit_typing();
        let current = self.snapshot("edit");
        let entry = self.history.redo(current)?;
        self.restore_entry(&entry);
        self.message = "redo diagram edit".to_string();
        Some(entry.description)
    }

    fn restore_entry(&mut self, entry: &HistoryEntry) {
        self.source = entry.source.clone();
        self.selected = entry.selected.clone();
        self.form = None;
        if self.doc == DiagramDoc::Mermaid {
            match parse(&self.source) {
                Ok(diagram) => {
                    self.parsed = Some(diagram);
                    self.parse_error = None;
                }
                Err(error) => {
                    self.parse_error = Some(error);
                }
            }
        }
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }
}

/// The reason a Mermaid menu row is greyed for the active diagram, or `None` when it applies.
/// Kept as a pure function so menu behaviour is testable without opening a window.
pub fn mermaid_menu_reason(
    id: &str,
    capabilities: Option<&DiagramCapabilities>,
    has_selection: bool,
    source_invalid: bool,
) -> Option<&'static str> {
    if !id.starts_with("menu.mermaid_") {
        return None;
    }
    if matches!(
        id,
        "menu.mermaid_open" | "menu.mermaid_new" | "menu.mermaid_source" | "menu.mermaid_close"
    ) {
        return None;
    }
    if source_invalid {
        return Some("menu.reason.fix_source");
    }
    let Some(caps) = capabilities else {
        return Some("menu.reason.no_mermaid");
    };
    match id {
        "menu.mermaid_add_node" => {
            if caps.add_item.is_none() {
                Some("menu.reason.no_add_action")
            } else {
                None
            }
        }
        "menu.mermaid_add_edge" => {
            if caps.add_relation {
                None
            } else {
                Some("menu.reason.no_add_relation")
            }
        }
        "menu.mermaid_delete_node" => {
            if !caps.delete_selection {
                Some("menu.reason.no_delete_action")
            } else if !has_selection {
                Some("menu.reason.select_item_first")
            } else {
                None
            }
        }
        "menu.mermaid_direction" => {
            if caps.direction.is_none() {
                Some("menu.reason.no_direction")
            } else {
                None
            }
        }
        "menu.mermaid_properties" => None,
        "menu.mermaid_export_svg" | "menu.mermaid_export_png" => None,
        _ => None,
    }
}

/// The display title of a diagram tab: the file's own name (extension included, like a PDF or
/// loose file) when the tab is backed by a vault file, else the generic editor title supplied by
/// the caller (a new or inline diagram). Pure so the naming is testable without a window.
pub fn diagram_tab_title(path: Option<&str>, fallback: &str) -> String {
    path.and_then(|path| path.rsplit(|ch| ch == '/' || ch == '\\').next())
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| fallback.to_string())
}

/// The node id under a connection drag pointer, or `None` when the pointer is over empty canvas
/// space or the source node itself. Pure geometry over the parsed layout.
pub fn diagram_connect_target_at(
    diagram: &Diagram,
    source: &str,
    pointer: Point,
) -> Option<String> {
    diagram
        .node_at(pointer.x, pointer.y)
        .filter(|node| node.id != source)
        .map(|node| node.id.clone())
}

/// What releasing a connection drag does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiagramConnectDrop {
    /// Connect the source to an existing target node with its real id.
    Edge { from: String, to: String },
    /// Spawn a new node connected from the source (empty canvas release, or a socket click).
    NewNode { from: String },
}

/// Resolve a socket release at board-local `pointer`: another node connects source→target, empty
/// canvas spawns a connected node, and a click that stayed on the source's own socket spawns too.
/// A drag released back over the source node cancels instead of making a self-loop.
pub fn diagram_connect_drop(
    diagram: &Diagram,
    source: &str,
    pointer: Point,
    moved: bool,
) -> Option<DiagramConnectDrop> {
    if let Some(target) = diagram_connect_target_at(diagram, source, pointer) {
        return Some(DiagramConnectDrop::Edge {
            from: source.to_string(),
            to: target,
        });
    }
    if diagram.node_at(pointer.x, pointer.y).is_some() && moved {
        return None;
    }
    Some(DiagramConnectDrop::NewNode {
        from: source.to_string(),
    })
}

/// The three corners of an arrowhead `size` long at `to`, pointing from `from` (SURF-8, D260): the tip at `to`,
/// the base `size` back along the edge, `size` wide. `None` for an edge of no length.
pub fn arrowhead(from: (f32, f32), to: (f32, f32), size: f32) -> Option<[(f32, f32); 3]> {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let len = (dx * dx + dy * dy).sqrt();
    if len < f32::EPSILON {
        return None;
    }
    let (ux, uy) = (dx / len, dy / len);
    let base = (to.0 - ux * size, to.1 - uy * size);
    let half = size / 2.0;
    Some([
        to,
        (base.0 - uy * half, base.1 + ux * half),
        (base.0 + uy * half, base.1 - ux * half),
    ])
}

#[cfg(test)]
mod tests {
    #[test]
    fn d260_an_arrowhead_points_at_the_target_along_the_edge() {
        let tri = super::arrowhead((0.0, 0.0), (0.0, 10.0), 8.0).expect("an edge");
        assert_eq!(tri[0], (0.0, 10.0));
        assert_eq!(tri[1], (-4.0, 2.0));
        assert_eq!(tri[2], (4.0, 2.0));
        assert!(super::arrowhead((1.0, 1.0), (1.0, 1.0), 8.0).is_none());
    }

    use super::*;
    use regolith_markdown_mermaid_editor::NodeShape;

    #[test]
    fn a_new_mermaid_document_parses_and_has_a_kind() {
        let state = DiagramState::new(DiagramDoc::Mermaid, String::new());
        let diagram = state.diagram().expect("the starter graph is valid");
        assert_eq!(diagram.nodes.len(), 2);
        assert_eq!(diagram.edges.len(), 1);
        assert!(!state.svg().expect("renders").is_empty());
    }

    #[test]
    fn visual_edits_replace_the_source_and_report_what_changed() {
        let mut state = DiagramState::new(DiagramDoc::Mermaid, String::new());
        let before = state.source.clone();
        let description = state
            .apply(&Edit::AddNode {
                id: "C".to_string(),
                label: "Choice".to_string(),
                shape: NodeShape::Rectangle,
            })
            .expect("adds a node");
        assert_ne!(state.source, before);
        assert!(state.source.contains("Choice"), "{}", state.source);
        assert!(!description.is_empty());
        assert!(state.diagram().expect("still parses").nodes.len() == 3);
    }

    #[test]
    fn source_edits_reparse_and_report_diagnostics_without_losing_the_text() {
        let mut state = DiagramState::new(DiagramDoc::Mermaid, String::new());
        state
            .set_source("flowchart TD\n  X-->Y".to_string())
            .expect("valid source");
        assert_eq!(state.source, "flowchart TD\n  X-->Y");
        let damaged = "flowchart TD\n  subgraph Group\n  A --> B\n";
        let error = state
            .set_source(damaged.to_string())
            .expect_err("an unclosed subgraph is reported");
        assert!(!error.to_string().is_empty());
        assert_eq!(state.source, damaged, "the text is kept");
        assert!(state.source_invalid());
        assert!(state.stale_preview(), "the last valid drawing is kept");
        let refused = state
            .apply(&Edit::AddNode {
                id: "Q".to_string(),
                label: "Q".to_string(),
                shape: NodeShape::Rectangle,
            })
            .expect_err("visual edits are refused while the source is invalid");
        assert!(refused.to_string().contains("fix the source"));
        assert!(state.svg().unwrap_err().0.contains("source invalid"));
    }

    #[test]
    fn history_undoes_visual_and_typed_edits_per_tab_and_undo_restores_the_source() {
        let mut state = DiagramState::new(DiagramDoc::Mermaid, String::new());
        let original = state.source.clone();
        state
            .apply(&Edit::AddNode {
                id: "C".to_string(),
                label: "Choice".to_string(),
                shape: NodeShape::Rectangle,
            })
            .expect("first edit");
        let after_first = state.source.clone();
        state
            .set_source("flowchart TD\n  X-->Y".to_string())
            .expect("typing 1");
        state
            .set_source("flowchart TD\n  X-->Y\n  Y-->Z".to_string())
            .expect("typing 2");
        let after_typing = state.source.clone();
        assert!(state.undo().is_some(), "typing burst undoes as one step");
        assert_eq!(state.source, after_first);
        assert!(state.undo().is_some(), "visual edit undoes");
        assert_eq!(state.source, original);
        assert!(state.redo().is_some());
        assert_eq!(state.source, after_first);
        let _ = after_typing;
    }

    #[test]
    fn new_diagrams_name_their_extension() {
        assert_eq!(
            DiagramState::new(DiagramDoc::Mermaid, String::new()).extension(),
            "mermaid",
            "new Mermaid files use .mermaid; existing .mmd files save back to their path"
        );
        assert_eq!(
            DiagramState::new(DiagramDoc::Drawio, String::new()).extension(),
            "drawio"
        );
        assert_eq!(
            DiagramState::new(DiagramDoc::Excalidraw, String::new()).extension(),
            "excalidraw"
        );
    }

    #[test]
    fn excalidraw_and_drawio_export_without_a_browser() {
        let scene = r#"{"type":"excalidraw","elements":[{"type":"rectangle","x":0,"y":0,"width":40,"height":20}]}"#;
        let state = DiagramState::new(DiagramDoc::Excalidraw, scene.to_string());
        assert!(state.svg().expect("draws the scene").contains("<rect"));
        let state = DiagramState::new(
            DiagramDoc::Drawio,
            "<mxfile><mxGraphModel><root><mxCell id=\"0\"/></root></mxGraphModel></mxfile>"
                .to_string(),
        );
        assert!(state.svg().expect("draws the diagram").starts_with("<svg"));
    }

    #[test]
    fn png_export_produces_real_bytes() {
        let state = DiagramState::new(DiagramDoc::Mermaid, String::new());
        let png = state.png(320, 180).expect("rasterises");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    }

    #[test]
    fn non_mermaid_documents_reject_visual_node_edits_clearly() {
        let state = DiagramState::new(DiagramDoc::Excalidraw, "{}".to_string());
        let error = state.diagram().expect_err("no Mermaid model");
        assert_eq!(
            error.kind,
            regolith_markdown_mermaid_editor::ErrorKind::Unsupported
        );
    }
}
