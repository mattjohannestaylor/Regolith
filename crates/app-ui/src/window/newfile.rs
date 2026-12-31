//! File → New standalone file: create a valid starter file beside the active note and open it in
//! the existing viewer/editor for its type.
//!
//! The file is written through [`crate::durable::write_new`], never through the note-session save
//! path, so binary PDF bytes and attachments keep their own file types. Mermaid, draw.io,
//! Excalidraw and PDF then open through the same `click_file` dispatch as a tree click; `.json`
//! and `.txt` open in the existing editable text (`TabView::Loose`) tab, whose buffer, autosave,
//! conflict check and save path are independent of the vault's Markdown note index.
//!
//! The Insert menu's new-file actions share the same starter and collision-free naming paths,
//! but leave the note open: Insert → PDF → Insert new PDF writes a blank PDF through `write_new`
//! and Insert → Canvas → Insert new canvas writes a blank board through
//! [`create_canvas_file_atomic`], then each inserts its `![[path]]` embed at the caret.

use super::*;

use regolith_markdown_diagram_view::canvas::CanvasDoc;

/// One kind of standalone file the File menu can create.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NewFileKind {
    Mermaid,
    Drawio,
    Excalidraw,
    Pdf,
    Json,
    Txt,
}

impl NewFileKind {
    /// The extension without a dot. New Mermaid files use `.mermaid`; existing `.mmd` files stay
    /// readable and save back to their own path (`diagram_doc_for_path` accepts both).
    fn extension(self) -> &'static str {
        match self {
            NewFileKind::Mermaid => "mermaid",
            NewFileKind::Drawio => "drawio",
            NewFileKind::Excalidraw => "excalidraw",
            NewFileKind::Pdf => "pdf",
            NewFileKind::Json => "json",
            NewFileKind::Txt => "txt",
        }
    }

    /// A short name for the creation log line.
    fn log_name(self) -> &'static str {
        match self {
            NewFileKind::Mermaid => "Mermaid diagram",
            NewFileKind::Drawio => "draw.io drawing",
            NewFileKind::Excalidraw => "Excalidraw drawing",
            NewFileKind::Pdf => "PDF",
            NewFileKind::Json => "JSON file",
            NewFileKind::Txt => "text file",
        }
    }
}

impl RootView {
    /// File → New Mermaid diagram: create a `.mermaid` file with a valid starter drawing and open
    /// it in the native Mermaid editor.
    pub(super) fn new_mermaid_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_standalone_file(NewFileKind::Mermaid, window, cx);
    }

    /// File → New draw.io drawing: create a valid `.drawio` document and open the native editor.
    pub(super) fn new_drawio_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_standalone_file(NewFileKind::Drawio, window, cx);
    }

    /// File → New Excalidraw drawing: create a valid `.excalidraw` scene and open the native editor.
    pub(super) fn new_excalidraw_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_standalone_file(NewFileKind::Excalidraw, window, cx);
    }

    /// File → New PDF: create a valid blank one-page PDF and open it in the PDF viewer.
    pub(super) fn new_pdf_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_standalone_file(NewFileKind::Pdf, window, cx);
    }

    /// File → New JSON file: create an empty JSON object and open it in an editable text tab.
    pub(super) fn new_json_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_standalone_file(NewFileKind::Json, window, cx);
    }

    /// File → New text file: create an empty `.txt` file and open it in an editable text tab.
    pub(super) fn new_txt_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.new_standalone_file(NewFileKind::Txt, window, cx);
    }

    /// Insert → PDF → Insert new PDF: create a collision-free blank PDF through the File → New
    /// PDF starter and durable write path, refresh the tree, and put its `![[path]]` embed at the
    /// caret without leaving the note.
    pub(super) fn insert_new_pdf_embed(&mut self, cx: &mut Context<Self>) {
        if !self.insert_new_file_target_ready("PDF", cx) {
            return;
        }
        let kind = NewFileKind::Pdf;
        let bytes = match self.standalone_starter_bytes(kind) {
            Ok(bytes) => bytes,
            Err(reason) => {
                self.report_failure("status.file_create_failed", kind.log_name(), &reason);
                cx.notify();
                return;
            }
        };
        let folder = self.new_note_folder();
        let Some(path) =
            self.write_untitled_standalone(&folder, kind.extension(), kind.log_name(), &bytes, cx)
        else {
            return;
        };
        self.insert_created_file_embed(&path, "PDF", cx);
    }

    /// Insert → Canvas → Insert new canvas: create a valid blank `.canvas` board beside the active
    /// note through the existing atomic canvas write, refresh the tree, and put its `![[path]]`
    /// embed at the caret without leaving the note.
    pub(super) fn insert_new_canvas_embed(&mut self, cx: &mut Context<Self>) {
        if !self.insert_new_file_target_ready("canvas", cx) {
            return;
        }
        let folder = self.new_note_folder();
        let mut taken = self.files.clone();
        let text = CanvasDoc::default().to_json_string();
        let mut created = None;
        for _ in 0..100 {
            let Some(path) = untitled_path_with_extension(&folder, "canvas", &taken) else {
                self.status = self.msg("status.no_free_name");
                cx.notify();
                return;
            };
            match create_canvas_file_atomic(&self.vault_root, &path, &text) {
                Ok(()) => {
                    created = Some(path);
                    break;
                }
                Err(CanvasCreateError::AlreadyExists) => taken.push(path),
                Err(CanvasCreateError::Io(reason)) => {
                    self.report_failure("status.file_create_failed", path.as_str(), &reason);
                    cx.notify();
                    return;
                }
            }
        }
        let Some(path) = created else {
            self.status = self.msg("status.no_free_name");
            cx.notify();
            return;
        };
        self.log
            .event("canvas", &format!("created {}", path.as_str()));
        self.refresh_files();
        self.insert_created_file_embed(&path, "canvas", cx);
    }

    /// Whether the active tab can take a new file's embed at the caret: a writable note (or loose
    /// Markdown file) with a vault open to create the file in. Logs the refusal.
    fn insert_new_file_target_ready(&mut self, what: &str, cx: &mut Context<Self>) -> bool {
        if !matches!(self.tab().view, TabView::Note | TabView::Loose) {
            self.log
                .event("insert", &format!("new {what} refused: no note is open"));
            self.status = self.msg("menu.reason.no_note");
            cx.notify();
            return false;
        }
        if self.window_id.is_none() || self.session_id.is_none() {
            self.log
                .event("insert", &format!("new {what} refused: no vault is open"));
            self.status = self.msg("status.no_vault_open");
            cx.notify();
            return false;
        }
        if self.editor().read(cx).is_read_only() {
            self.log.event(
                "insert",
                &format!("new {what} refused: the note is read-only"),
            );
            self.status = self.msg("insert.needs_note");
            cx.notify();
            return false;
        }
        true
    }

    /// Put a newly created file's wikilink embed at the caret, report it in the status line and
    /// log the insertion; the calling creation already logged the file and refreshed the tree.
    fn insert_created_file_embed(&mut self, path: &VaultPath, what: &str, cx: &mut Context<Self>) {
        self.insert_editor_text(&format!("![[{}]]", path.as_str()), cx);
        self.log.event(
            "insert",
            &format!("inserted new {what} {} at the caret", path.as_str()),
        );
        self.status = self.msgf("insert.inserted", &[("name", path.file_name())]);
        cx.notify();
    }

    /// The starter bytes for a new standalone file. A failure (for example the PDF writer) is
    /// reported before any file is created, so invalid bytes are never written.
    fn standalone_starter_bytes(&self, kind: NewFileKind) -> Result<Vec<u8>, String> {
        Ok(match kind {
            NewFileKind::Mermaid => crate::contract::MERMAID_STARTER.as_bytes().to_vec(),
            NewFileKind::Drawio => EXAMPLE_DRAWIO.as_bytes().to_vec(),
            NewFileKind::Excalidraw => example_excalidraw_scene(self.palette).into_bytes(),
            NewFileKind::Pdf => {
                use regolith_markdown_pdf_core::{MinimalPdfWriter, PdfPage, PdfWriter};
                MinimalPdfWriter
                    .write(
                        &[PdfPage {
                            width: 595.0,
                            height: 842.0,
                            ops: Vec::new(),
                        }],
                        "Untitled",
                    )
                    .map_err(|error| format!("the PDF writer failed: {error:?}"))?
            }
            NewFileKind::Json => b"{}\n".to_vec(),
            NewFileKind::Txt => Vec::new(),
        })
    }

    /// Write `bytes` as a collision-free `Untitled.<extension>` beside the active note (or at the
    /// vault top), log the creation and refresh the file tree, without opening a tab. Returns
    /// `None` after reporting the failure or when every untitled name is taken.
    fn write_untitled_standalone(
        &mut self,
        folder: &str,
        extension: &str,
        what: &str,
        bytes: &[u8],
        cx: &mut Context<Self>,
    ) -> Option<VaultPath> {
        let mut taken = self.files.clone();
        let mut created = None;
        for _ in 0..100 {
            let Some(path) = untitled_path_with_extension(folder, extension, &taken) else {
                self.status = self.msg("status.no_free_name");
                cx.notify();
                return None;
            };
            let full = self.vault_root.join(path.as_str());
            match crate::durable::write_new(&full, bytes) {
                Ok(()) => {
                    created = Some(path);
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    // The list on screen can be behind the disk; try the next free name.
                    taken.push(path);
                }
                Err(error) => {
                    self.report_failure(
                        "status.file_create_failed",
                        path.as_str(),
                        &error.to_string(),
                    );
                    cx.notify();
                    return None;
                }
            }
        }
        let Some(path) = created else {
            self.status = self.msg("status.no_free_name");
            cx.notify();
            return None;
        };
        self.log
            .event("file", &format!("created {} ({what})", path.as_str()));
        self.refresh_files();
        Some(path)
    }

    /// Create a collision-free `Untitled.<ext>` beside the active note (or at the vault top when
    /// there is no note folder), refresh the tree, log the creation and open it in its existing
    /// tab/viewer.
    fn new_standalone_file(
        &mut self,
        kind: NewFileKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = self.new_note_folder();
        self.new_standalone_file_in(kind, &folder, window, cx);
    }

    /// Create a standalone file of `kind` inside `folder` (the folder right-click menu), or
    /// beside the active note when the folder is the one the File menu targets. Refreshes the
    /// tree and opens it in its matching viewer or editor.
    pub(super) fn new_standalone_file_in(
        &mut self,
        kind: NewFileKind,
        folder: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.window_id.is_none() || self.session_id.is_none() {
            self.log.event(
                "file",
                &format!("not created: no vault is open ({})", kind.extension()),
            );
            self.status = self.msg("status.no_vault_open");
            cx.notify();
            return;
        }
        let bytes = match self.standalone_starter_bytes(kind) {
            Ok(bytes) => bytes,
            Err(reason) => {
                self.report_failure("status.file_create_failed", kind.log_name(), &reason);
                cx.notify();
                return;
            }
        };
        if !self.leave_active_tab(cx) {
            return;
        }
        let Some(path) =
            self.write_untitled_standalone(folder, kind.extension(), kind.log_name(), &bytes, cx)
        else {
            return;
        };
        match kind {
            NewFileKind::Json | NewFileKind::Txt => {
                let absolute = self.vault_root.join(path.as_str());
                if self.open_loose_tab(absolute, window, cx).is_some() {
                    self.status = self.msgf("status.created", &[("name", path.file_name())]);
                }
            }
            _ => {
                self.click_file(path.as_str(), window, cx);
                self.status = self.msgf("status.created", &[("name", path.file_name())]);
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_file_kinds_name_their_extension_and_log_label() {
        for (kind, extension, label) in [
            (NewFileKind::Mermaid, "mermaid", "Mermaid diagram"),
            (NewFileKind::Drawio, "drawio", "draw.io drawing"),
            (NewFileKind::Excalidraw, "excalidraw", "Excalidraw drawing"),
            (NewFileKind::Pdf, "pdf", "PDF"),
            (NewFileKind::Json, "json", "JSON file"),
            (NewFileKind::Txt, "txt", "text file"),
        ] {
            assert_eq!(kind.extension(), extension, "{kind:?}");
            assert_eq!(kind.log_name(), label, "{kind:?}");
        }
        assert_ne!(
            NewFileKind::Mermaid.extension(),
            "mmd",
            "new Mermaid files use .mermaid; .mmd stays a compatibility extension"
        );
    }
}
