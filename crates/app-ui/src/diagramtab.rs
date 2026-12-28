//! Per-tab state for the native diagram views (D151, D163, D164).
//!
//! The GPUI view in `window.rs` owns the pixels; this module owns the document: which kind of file is
//! open, its source text, the last parse/export result and a status line. Keeping the state plain
//! Rust means the source-sync and export rules can be tested without opening a window.
//!
//! Licence: AGPL-3.0-or-later (D102, D369).

use std::fmt;

use regolith_markdown_diagram_view::{DiagramError, detect, to_png, to_svg};
use regolith_markdown_mermaid_editor::{
    ApplyResult, Diagram, Edit, EditorError, ThemeKind, apply_edit, parse, render_svg,
};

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
    /// The file's bytes when it was last read or written, to notice a change made outside (D7).
    pub on_disk: Option<Vec<u8>>,
    /// The source as it was opened or last saved, to know whether closing would lose work (D23).
    pub kept: String,
    /// The most recent status message for the status bar.
    pub message: String,
    /// The id of the node picked on the canvas, used by the property editors.
    pub selected: Option<String>,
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
            DiagramDoc::Mermaid => "mmd",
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
        Self {
            doc,
            kept: source.clone(),
            source,
            path: None,
            on_disk: None,
            message: format!("{} ready", doc.label()),
            selected: None,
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

    /// Draw the document as an SVG string. Mermaid goes through the renderer; Excalidraw and draw.io
    /// go through the pure-Rust viewer. Neither path uses a browser or a JavaScript engine.
    pub fn svg(&self) -> Result<String, DiagramStatus> {
        match self.doc {
            DiagramDoc::Mermaid => render_svg(&self.source, ThemeKind::Modern)
                .map_err(|e| DiagramStatus(e.to_string())),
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

    /// Apply a visual edit, replacing the source with the model's minimal byte-preserving edit. The
    /// returned description is suitable for the status bar and the app log.
    pub fn apply(&mut self, edit: &Edit) -> Result<String, DiagramStatus> {
        let result: ApplyResult = apply_edit(&self.source, edit)
            .map_err(|e: EditorError| DiagramStatus(e.to_string()))?;
        self.source = result.source;
        self.message = result.description.clone();
        Ok(result.description)
    }

    /// Replace the source from the text box and report whether it still parses. This is the source
    /// side of two-way sync: a valid source is drawn immediately, an invalid one keeps the last
    /// drawing and shows the diagnostic.
    pub fn set_source(&mut self, source: String) -> Result<(), DiagramStatus> {
        self.source = source;
        match self.diagram() {
            Ok(_) => {
                self.message = format!("{} source updated", self.doc.label());
                Ok(())
            }
            Err(e) => {
                self.message = e.to_string();
                Err(DiagramStatus(self.message.clone()))
            }
        }
    }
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
