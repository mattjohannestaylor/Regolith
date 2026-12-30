//! The PDF pane: the engine handle, the page pictures and every PDF action (REQ-PDF-1, REQ-PDF-2).
//!
//! The engine is required and never falls back silently (D159); the pane keeps its own pictures,
//! search state and annotations on the tab.

use super::*;

/// One page's picture as the window drew it, at the zoom it was made for (REQ-PDF-1).
pub(super) struct PageDrawn {
    pub(super) zoom_percent: u32,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) image: Arc<RenderImage>,
}

/// The PDF open in the pane (REQ-PDF-1): its path, the viewer state, and the pictures already made.
pub(super) struct PdfPane {
    pub(super) path: VaultPath,
    pub(super) view: PdfView,
    pub(super) images: std::collections::HashMap<usize, PageDrawn>,
    /// What the user has typed into the password field (REQ-PDF-1). Never logged, and cleared after each attempt.
    pub(super) password: String,
    /// The Find bar's text box, made the first time the bar is opened, and whether the bar is showing (REQ-PDF-2).
    pub(super) find: Option<Entity<TextBox>>,
    pub(super) find_open: bool,
    /// Why this file cannot be searched or selected, when the engine has no text layer for it (read once, on open).
    pub(super) no_text: Option<String>,
    /// Where each drawn page is on the screen, written while the page is painted, so a mouse position can be turned
    /// into a point of the page.
    pub(super) page_bounds: Rc<RefCell<std::collections::HashMap<usize, Bounds<gpui::Pixels>>>>,
    /// Whether the left button went down on a page and has not come up (a selection is being dragged).
    pub(super) dragging: bool,
    /// Highlights from the sidecar next to the PDF (REQ-PDF-2, D14). They are drawn on the pages; the
    /// PDF itself is never changed.
    pub(super) annotations: Vec<Annotation>,
    /// Why the sidecar could not be read, if it could not.
    pub(super) annotation_error: Option<String>,
    /// Why the file could not be read from the vault, if it could not; shown in place of the pages so a
    /// failed open is never a blank pane.
    pub(super) read_error: Option<String>,
    /// Whether the outline panel is showing (REQ-PDF-2).
    pub(super) outline_open: bool,
    /// Whether the form-field editor panel is showing (D170).
    pub(super) form_open: bool,
    /// One text box per editable form field, with the field name it writes (D170).
    pub(super) form_inputs: Vec<(String, Entity<TextBox>)>,
    /// What the last field write did, shown beside the boxes.
    pub(super) form_status: Option<String>,
    /// The size of the pages area in the last frame, recorded by a canvas, so fit width uses the real
    /// pane width rather than an estimate (SURF-6).
    pub(super) area: Rc<RefCell<(f32, f32)>>,
    /// Whether zoom follows the pane width: SURF-6's default zoom is fit width, and it stays
    /// fitted while the pane's layout settles and the window is resized, until the user picks a
    /// zoom (the +/− buttons or fit page) or fit width is pressed again.
    pub(super) fit_width: bool,
    /// The area the last fitted frame measured, so the fit is only redone when it changes.
    pub(super) area_last: Option<(f32, f32)>,
    /// The page-number box in the toolbar (SURF-6), made the first time the pane is drawn, and the
    /// page number its text was last set from, so typing is not overwritten every frame.
    pub(super) page_input: Option<Entity<TextBox>>,
    pub(super) page_input_page: usize,
}

impl PdfPane {
    pub(super) fn new(path: VaultPath, view: PdfView) -> PdfPane {
        let no_text = view.text_unavailable();
        PdfPane {
            path,
            view,
            images: std::collections::HashMap::new(),
            password: String::new(),
            find: None,
            find_open: false,
            no_text,
            page_bounds: Rc::new(RefCell::new(std::collections::HashMap::new())),
            dragging: false,
            annotations: Vec::new(),
            annotation_error: None,
            read_error: None,
            outline_open: false,
            form_open: false,
            form_inputs: Vec::new(),
            form_status: None,
            area: Rc::new(RefCell::new((0.0, 0.0))),
            fit_width: true,
            area_last: None,
            page_input: None,
            page_input_page: 0,
        }
    }
}

/// The PDF engine (D120, D159): PDFium is required. If its library cannot be loaded the app is broken for PDFs;
/// there is no silent fallback to a backend with fewer features. The reason is kept for the log and for the pane.
pub(super) struct PdfEngine {
    pub(super) backend: Option<Box<dyn PdfBackend>>,
    pub(super) broken: Option<String>,
}

pub(super) fn pdf_engine() -> &'static PdfEngine {
    static ENGINE: std::sync::OnceLock<PdfEngine> = std::sync::OnceLock::new();
    ENGINE.get_or_init(|| match PdfiumBackend::new() {
        Ok(backend) => PdfEngine {
            backend: Some(Box::new(backend)),
            broken: None,
        },
        Err(reason) => PdfEngine {
            backend: None,
            broken: Some(reason),
        },
    })
}

/// Open a PDF with the required backend, or a view that says why the app is broken (D159).
pub(super) fn open_pdf_view(bytes: &[u8], password: Option<&str>) -> PdfView {
    let engine = pdf_engine();
    match engine.backend.as_deref() {
        Some(backend) => PdfView::open(backend, bytes, password),
        None => PdfView::broken(engine.broken.as_deref().unwrap_or("unknown reason")),
    }
}

/// A coloured rectangle laid over a page. `rect` is in points from the top left of the page and is drawn at `zoom`.
pub(super) fn page_overlay(rect: &RectF, zoom: f32, colour: gpui::Rgba) -> Div {
    div()
        .absolute()
        .left(px(rect.x * zoom))
        .top(px(rect.y * zoom))
        .w(px(rect.width * zoom))
        .h(px(rect.height * zoom))
        .bg(colour)
}

/// Turns a page bitmap into the picture the window draws. The bitmap is RGBA and gpui draws BGRA, so red and blue
/// swap. When the window is dark, the page is inverted first (REQ-PDF-1).
pub(super) fn page_picture(page: &PageImage, dark: bool) -> Option<Arc<RenderImage>> {
    let mut pixels = if dark {
        dark_invert(&page.rgba)
    } else {
        page.rgba.clone()
    };
    for px in pixels.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    let buffer = image::RgbaImage::from_raw(page.width, page.height, pixels)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

/// A PDF error in words.
pub(super) fn pdf_reason(error: &regolith_markdown_pdf_core::PdfError) -> String {
    use regolith_markdown_pdf_core::PdfError;
    match error {
        PdfError::PasswordRequired => "the file needs a password".to_string(),
        PdfError::WrongPassword => "the password is wrong".to_string(),
        PdfError::Damaged(why) => format!("the file is damaged ({why})"),
        PdfError::Unsupported(why) => format!("not supported: {why}"),
    }
}

impl RootView {
    /// Opens a PDF in the pane (REQ-PDF-1, REQ-PDF-2). The bytes come from the vault, and the decoder is the hayro
    /// backend, reached only through the `pdf-core` trait. A file that cannot be shown is still opened in the pane,
    /// which then gives the reason.
    pub(super) fn open_pdf(&mut self, path: &VaultPath, cx: &mut Context<Self>) {
        let name = path.file_name().to_string();
        if self.tab().view == TabView::Pdf
            && self.pdf.as_ref().is_some_and(|pane| pane.path == *path)
        {
            return;
        }
        // A PDF is a tab of its own, not a mode that replaces the note (A1). The editor handle is shared with
        // the tab we came from: a PDF tab never renders an editor.
        self.stash_active_tab();
        let editor = self.editor();
        self.tabs.open(NoteTab {
            trail: Default::default(),
            open: None,
            editor,
            scroll: ScrollHandle::new(),
            pdf: None,
            graph: None,
            history: None,
            trash: None,
            attachment: None,
            diagram: None,
            drawio: None,
            base: None,
            diagram_source_input: None,
            diagram_property_input: None,
            canvas: None,
            panel: None,
            calendar: None,
            todo: None,
            foreign: None,
            loose: None,
            view: TabView::Pdf,
            collapsed: BTreeSet::new(),
        });
        let read = self.with_session(|s| s.read_file(path));
        match read.unwrap_or_else(|| Err(WorkspaceError::Unknown("no vault is open".to_string()))) {
            Ok(file) => {
                if let Some(reason) = &pdf_engine().broken {
                    self.log
                        .event("error", &format!("PDF engine is missing: {reason}"));
                }
                let view = open_pdf_view(&file.bytes, None);
                let state = if view.failure().is_some() {
                    "not open"
                } else {
                    "open"
                };
                self.log.event("open", &format!("pdf {name}: {state}"));
                let mut pane = PdfPane::new(path.clone(), view);
                match pdfannotations::load(&self.vault_root, path) {
                    Ok(annotations) => pane.annotations = annotations,
                    Err(reason) => {
                        pane.annotation_error = Some(reason.clone());
                        self.log
                            .event("pdf", &format!("annotations of {name}: {reason}"));
                    }
                }
                self.pdf = Some(pane);
                self.status = self.msgf("status.opened", &[("name", &name)]);
            }
            Err(e) => {
                let reason = self.failure_text(&e);
                self.log
                    .event("error", &format!("reading {name}: {reason}"));
                self.status = self.msgf(
                    "status.open_failed",
                    &[("name", &name), ("reason", &reason)],
                );
                // Keep the tab and a pane that says why: a blank PDF tab with no message was
                // indistinguishable from a file still loading.
                let mut pane = PdfPane::new(
                    path.clone(),
                    PdfView::broken("the file could not be read from the vault"),
                );
                pane.read_error = Some(reason);
                self.pdf = Some(pane);
            }
        }
        cx.notify();
    }

    /// Opens the Find bar of the open PDF, or closes it (REQ-PDF-2, `ctrl-f`). The text box is made the first time.
    pub(super) fn pdf_toggle_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.pdf.as_ref().map(|pane| pane.find_open) else {
            return;
        };
        if open {
            if let Some(pane) = self.pdf.as_mut() {
                pane.find_open = false;
                pane.view.clear_search();
            }
            self.note_find_refocus = true;
            self.log.event("pdf", "find toggled");
            cx.notify();
            return;
        }
        if self.pdf.as_ref().is_some_and(|pane| pane.find.is_none()) {
            let placeholder = self.msg("pdf.find_placeholder");
            let find = cx.new(|cx| TextBox::new(placeholder, window, cx));
            cx.subscribe(
                &find,
                |this: &mut RootView, source, event: &TextBoxEvent, cx| {
                    this.on_find_event(&source, *event, cx);
                },
            )
            .detach();
            if let Some(pane) = self.pdf.as_mut() {
                pane.find = Some(find);
            }
        }
        let find = self.pdf.as_ref().and_then(|pane| pane.find.clone());
        if let Some(pane) = self.pdf.as_mut() {
            pane.find_open = true;
        }
        if let Some(find) = find {
            find.update(cx, |find, cx| find.focus(window, cx));
        }
        self.log.event("pdf", "find toggled");
        cx.notify();
    }

    /// What the Find bar's text box did: a new search as the text changes, a step on Enter, Up and Down, and the bar
    /// closes on Escape (REQ-PDF-2).
    pub(super) fn on_find_event(
        &mut self,
        source: &Entity<TextBox>,
        event: TextBoxEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            TextBoxEvent::Changed => {
                let text = source.read(cx).text(cx);
                if let Some(pane) = self.pdf.as_mut() {
                    pane.view.search(text.trim());
                    pane.view.scroll_to_current_hit();
                }
            }
            TextBoxEvent::Submit | TextBoxEvent::Next => self.pdf_step_hit(true),
            TextBoxEvent::Previous => self.pdf_step_hit(false),
            TextBoxEvent::Cancel => {
                if let Some(pane) = self.pdf.as_mut() {
                    pane.find_open = false;
                    pane.view.clear_search();
                }
                self.note_find_refocus = true;
            }
        }
        cx.notify();
    }

    /// Moves to the next find, or the previous one, and scrolls to it.
    pub(super) fn pdf_step_hit(&mut self, forward: bool) {
        if let Some(pane) = self.pdf.as_mut() {
            pane.view.step_hit(forward);
            pane.view.scroll_to_current_hit();
        }
    }

    /// A mouse position in the window as a point of page `page`, in points from the top left of the page. `None` when
    /// the page has not been drawn yet.
    pub(super) fn pdf_point(
        &self,
        page: usize,
        position: gpui::Point<gpui::Pixels>,
    ) -> Option<(f32, f32)> {
        let pane = self.pdf.as_ref()?;
        let bounds = *pane.page_bounds.borrow().get(&page)?;
        let zoom = pane.view.zoom();
        if zoom <= 0.0 {
            return None;
        }
        Some((
            f32::from(position.x - bounds.origin.x) / zoom,
            f32::from(position.y - bounds.origin.y) / zoom,
        ))
    }

    /// The left button went down on a page: a selection starts there (REQ-PDF-2).
    pub(super) fn pdf_mouse_down(
        &mut self,
        page: usize,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some((x, y)) = self.pdf_point(page, position) else {
            return;
        };
        if let Some(pane) = self.pdf.as_mut() {
            pane.view.begin_selection(page, x, y);
            pane.dragging = true;
        }
        cx.notify();
    }

    /// The mouse moved over a page with the left button down: the selection grows to the pointer.
    pub(super) fn pdf_mouse_move(
        &mut self,
        page: usize,
        position: gpui::Point<gpui::Pixels>,
        pressed: bool,
        cx: &mut Context<Self>,
    ) {
        if !pressed {
            return;
        }
        let Some((x, y)) = self.pdf_point(page, position) else {
            return;
        };
        if let Some(pane) = self.pdf.as_mut()
            && pane.dragging
        {
            pane.view.extend_selection(page, x, y);
            cx.notify();
        }
    }

    /// The left button came up on a page. A click that selected nothing follows an internal link to its page.
    /// External links go through the same allowlist classification as note links (D336):
    /// only an allowlisted address reaches the OS opener, through the window's one gated
    /// helper; everything else a PDF `/URI` annotation carries is refused, never opened.
    pub(super) fn pdf_mouse_up(
        &mut self,
        page: usize,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some((x, y)) = self.pdf_point(page, position) else {
            return;
        };
        let mut follow = None;
        if let Some(pane) = self.pdf.as_mut() {
            pane.dragging = false;
            if !pane.view.has_selection() {
                follow = pane.view.link_at(page, x, y);
                pane.view.clear_selection();
            }
        }
        match follow {
            Some(PageLink::Internal { page: target, .. }) => {
                if let Some(pane) = self.pdf.as_mut() {
                    pane.view.go_to_page(target as usize);
                }
            }
            Some(PageLink::External { url, .. }) => match crate::crossvault::link_action(&url) {
                crate::crossvault::LinkAction::External => {
                    self.open_external_url(&url, cx);
                }
                _ => {
                    self.status = format!("Link not opened: unsupported address: {url}");
                    self.log.event("pdf", "refused an unsupported link address");
                }
            },
            None => {}
        }
        cx.notify();
    }

    /// Copies the selected text of the open PDF (REQ-PDF-2, `ctrl-c`).
    pub(super) fn copy_pdf_selection(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = self.pdf.as_mut() else {
            return;
        };
        if let Some(text) = pane.view.selected_text() {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
    }

    /// Highlights the current selection and writes it to the sidecar next to the PDF (REQ-PDF-2, D14).
    /// The PDF itself is never changed. A selection that cannot be read is a message, not a panic.
    pub(super) fn add_pdf_highlight(&mut self, cx: &mut Context<Self>) {
        let none_message = self.msg("pdf.highlight_none");
        let selection = self
            .pdf
            .as_mut()
            .and_then(|pane| pane.view.selected_for_annotation());
        let Some((page, rects, quote)) = selection else {
            self.status = none_message;
            cx.notify();
            return;
        };
        let pane = self.pdf.as_mut().expect("the PDF was open above");
        let lines = rects.len();
        let annotation = pdfannotations::add_highlight(&mut pane.annotations, page, rects, quote);
        let id = annotation.id.clone();
        let path = pane.path.clone();
        let saved = pdfannotations::save(&self.vault_root, &path, &pane.annotations);
        if saved.is_ok() {
            pane.view.clear_selection();
        } else if let Err(reason) = &saved {
            pane.annotation_error = Some(reason.clone());
        }
        match saved {
            Ok(()) => {
                self.log.event(
                    "pdf",
                    &format!("highlight {id} on page {page} of {}", path.file_name()),
                );
                self.status = self.msgf(
                    "pdf.highlight_added",
                    &[("page", &page.to_string()), ("n", &lines.to_string())],
                );
            }
            Err(reason) => {
                self.status = self.msgf("pdf.highlight_failed", &[("reason", &reason)]);
            }
        }
        cx.notify();
    }

    /// Removes a highlight and writes the remaining ones back to the sidecar (REQ-PDF-2).
    pub(super) fn delete_pdf_annotation(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(pane) = self.pdf.as_mut() else {
            return;
        };
        pane.annotations.retain(|a| a.id != id);
        let path = pane.path.clone();
        let annotations = pane.annotations.clone();
        let saved = pdfannotations::save(&self.vault_root, &path, &annotations);
        if let Err(reason) = &saved {
            pane.annotation_error = Some(reason.clone());
        }
        match saved {
            Ok(()) => self.log.event(
                "pdf",
                &format!("removed highlight {id} from {}", path.file_name()),
            ),
            Err(reason) => {
                self.status = self.msgf("pdf.highlight_failed", &[("reason", &reason)]);
            }
        }
        cx.notify();
    }

    /// Shows or hides the outline panel of the open PDF (REQ-PDF-2).
    pub(super) fn toggle_pdf_outline(&mut self, cx: &mut Context<Self>) {
        if let Some(pane) = self.pdf.as_mut() {
            pane.outline_open = !pane.outline_open;
        }
        cx.notify();
    }

    /// Scrolls to a page named by an outline entry.
    pub(super) fn pdf_goto_page(&mut self, page: u32, cx: &mut Context<Self>) {
        if let Some(pane) = self.pdf.as_mut() {
            pane.view.go_to_page(page as usize);
            self.log
                .event("pdf", &format!("jumped to page {}", page + 1));
        }
        cx.notify();
    }

    /// One page forward or back (MENU-2): the toolbar's two page buttons, callable from the menu and
    /// logging the same line.
    pub(super) fn pdf_page_step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(pane) = self.pdf.as_ref() else {
            return;
        };
        let page = pane.view.current_page();
        if forward {
            if page + 1 < pane.view.page_count() {
                self.pdf_goto_page((page + 1) as u32, cx);
                self.log.event("pdf", &format!("next page {}", page + 2));
            }
        } else if page > 0 {
            self.pdf_goto_page((page - 1) as u32, cx);
            self.log.event("pdf", &format!("previous page {}", page));
        }
    }

    /// The four zoom actions (MENU-2), one method each so the menu row and the toolbar button take the
    /// same path and log the same figure.
    pub(super) fn pdf_zoom_in(&mut self, cx: &mut Context<Self>) {
        if let Some(pane) = self.pdf.as_mut() {
            pane.view.zoom_in();
            pane.fit_width = false;
            self.log.event(
                "pdf",
                &format!("zoom in to {:.0}%", pane.view.zoom() * 100.0),
            );
        }
        cx.notify();
    }

    pub(super) fn pdf_zoom_out(&mut self, cx: &mut Context<Self>) {
        if let Some(pane) = self.pdf.as_mut() {
            pane.view.zoom_out();
            pane.fit_width = false;
            self.log.event(
                "pdf",
                &format!("zoom out to {:.0}%", pane.view.zoom() * 100.0),
            );
        }
        cx.notify();
    }

    pub(super) fn pdf_fit_width(&mut self, cx: &mut Context<Self>) {
        if let Some(pane) = self.pdf.as_mut() {
            let page = pane.view.current_page();
            pane.view.fit(page, FitMode::Width);
            pane.fit_width = true;
            pane.area_last = None;
            self.log.event(
                "pdf",
                &format!("fit width to {:.0}%", pane.view.zoom() * 100.0),
            );
        }
        cx.notify();
    }

    pub(super) fn pdf_fit_page(&mut self, cx: &mut Context<Self>) {
        if let Some(pane) = self.pdf.as_mut() {
            let page = pane.view.current_page();
            pane.view.fit(page, FitMode::Page);
            pane.fit_width = false;
            self.log.event(
                "pdf",
                &format!("fit page to {:.0}%", pane.view.zoom() * 100.0),
            );
        }
        cx.notify();
    }

    /// Closes the PDF tab (MENU-2). The toolbar's Close used to clear the pane and leave an empty PDF
    /// tab behind, so the tab looked open with nothing in it.
    ///
    /// MENU-2 item 6: the row is drawn on every tab, so it checks the surface first. Before this,
    /// PDF → Close on a note cleared the note's stashed pane and closed the note itself.
    pub(super) fn pdf_close_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.surface_ready(TabView::Pdf, "close pdf") {
            return;
        }
        self.pdf = None;
        self.close_active_tab(window, cx);
    }

    /// The page-number box's Enter (SURF-6): jump to the number before the slash when it is in
    /// range. Anything else leaves the page on screen and puts the box back to `n / N`.
    pub(super) fn on_page_box_submit(&mut self, source: &Entity<TextBox>, cx: &mut Context<Self>) {
        let text = source.read(cx).text(cx);
        let Some((count, current)) = self
            .pdf
            .as_ref()
            .map(|pane| (pane.view.page_count(), pane.view.current_page()))
        else {
            return;
        };
        let target = parse_page_number(&text)
            .filter(|number| *number >= 1 && *number <= count)
            .map(|number| number - 1);
        if let Some(page) = target {
            self.pdf_goto_page(page as u32, cx);
        }
        let page = target.unwrap_or(current);
        source.update(cx, |input, cx| {
            input.set_text(&format!("{} / {}", page + 1, count), cx)
        });
        if let Some(pane) = self.pdf.as_mut() {
            pane.page_input_page = page;
        }
    }

    /// Whether the open PDF is waiting for a password (REQ-PDF-1).
    pub(super) fn pdf_is_locked(&self) -> bool {
        self.pdf.as_ref().is_some_and(|pane| {
            matches!(
                pane.view.failure(),
                Some(PdfFailure::PasswordRequired | PdfFailure::WrongPassword)
            )
        })
    }

    /// Open the locked PDF again with the typed password (REQ-PDF-1). The field is cleared either way, and the
    /// password is not written to the log: only the outcome is.
    pub(super) fn retry_pdf_password(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = self.pdf.as_mut() else {
            return;
        };
        let password = std::mem::take(&mut pane.password);
        if password.is_empty() {
            return;
        }
        let path = pane.path.clone();
        let name = path.file_name().to_string();
        let read = self.with_session(|s| s.read_file(&path));
        let bytes = match read
            .unwrap_or_else(|| Err(WorkspaceError::Unknown("no vault is open".to_string())))
        {
            Ok(file) => file.bytes,
            Err(e) => {
                self.log.event("error", &format!("reading {name}: {e:?}"));
                return;
            }
        };
        let view = open_pdf_view(&bytes, Some(password.as_str()));
        let state = match view.failure() {
            None => "open",
            Some(PdfFailure::WrongPassword) => "wrong password",
            Some(_) => "not open",
        };
        self.log
            .event("open", &format!("pdf {name} with a password: {state}"));
        if let Some(pane) = self.pdf.as_mut() {
            pane.no_text = view.text_unavailable();
            pane.view = view;
            pane.images.clear();
        }
        cx.notify();
    }

    /// Log the result of one PDF edit, so every button leaves evidence (item 17, D160).
    pub(super) fn pdf_edit_result(
        &mut self,
        what: &str,
        result: Result<(), regolith_markdown_pdf_core::PdfError>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(()) => {
                self.log.event("pdf-edit", what);
                self.status = format!("PDF: {what}");
            }
            // D160: keep failures unmistakable so a XTEST cannot read them as the success marker.
            Err(e) => {
                let reason = pdf_reason(&e);
                self.log
                    .event("error", &format!("pdf edit {what} failed: {e:?}"));
                self.status = format!("PDF {what} failed: {reason}");
            }
        }
        cx.notify();
    }

    /// One labelled command button in the grouped PDF toolbar (D171). Direct buttons and dropdown rows
    /// both route through `pdf_edit`, so every command has the same log evidence.
    pub(super) fn pdf_edit_button(
        &self,
        op: PdfEditOp,
        label: SharedString,
        id: SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.fill_button(
            id,
            Content::Label(label.to_string()),
            Variant::Secondary,
            Size::Sm,
            ButtonState::default(),
            act(move |this, window, cx| this.pdf_edit(op, window, cx)),
            cx,
        )
    }

    /// The small chevron that opens one group's dropdown (D171).
    pub(super) fn pdf_cluster_chevron(
        &self,
        cluster: PdfToolCluster,
        id: SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let button = self.fill_button(
            id,
            Content::Icon("chevron-down"),
            Variant::Toggle,
            Size::Sm,
            ButtonState::on(self.pdf_tool_menu == Some(cluster)).tip(self.msg("pdf.more_tools")),
            act(move |this, _window, cx| {
                this.log.event("click", &format!("pdf toolbar {cluster:?}"));
                this.close_menu();
                this.context_menu = None;
                this.pdf_tool_menu = if this.pdf_tool_menu == Some(cluster) {
                    None
                } else {
                    Some(cluster)
                };
                cx.notify();
            }),
            cx,
        );
        let menu = (self.pdf_tool_menu == Some(cluster)).then(|| {
            div().absolute().left_0().top_full().child(
                gpui::deferred(
                    gpui::anchored()
                        .offset(gpui::point(px(0.), px(2.)))
                        .snap_to_window()
                        .child(self.pdf_tool_dropdown(cluster, cx)),
                )
                .with_priority(1),
            )
        });
        div()
            .relative()
            .flex_1()
            .min_w(px(0.))
            .child(button)
            .children(menu)
            .into_any_element()
    }

    /// A row inside a toolbar dropdown. It closes the dropdown before running the command.
    pub(super) fn pdf_dropdown_row(
        &self,
        op: PdfEditOp,
        label: SharedString,
        id: SharedString,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.menu_row(
            id,
            label.to_string(),
            None,
            false,
            false,
            None,
            act(move |this, window, cx| {
                this.pdf_tool_menu = None;
                this.pdf_edit(op, window, cx);
                cx.notify();
            }),
            cx,
        )
        .into_any_element()
    }

    /// Write one value into the open PDF and record what happened (D170).
    pub(super) fn pdf_apply_form_field(
        &mut self,
        name: &str,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let result = match self.pdf.as_mut() {
            Some(pane) => {
                let result = pane.view.set_form_field_value(name, &text);
                if result.is_ok() {
                    pane.images.clear();
                }
                result
            }
            None => Err(regolith_markdown_pdf_core::PdfError::Damaged(
                "no PDF is open".to_string(),
            )),
        };
        let status = match &result {
            Ok(()) => format!("{name} = {text}"),
            Err(e) => format!("{name}: {}", pdf_reason(e)),
        };
        if let Some(pane) = self.pdf.as_mut() {
            pane.form_status = Some(status);
        }
        self.pdf_edit_result(&format!("set form field {name}"), result, cx);
    }

    /// Perform one of the edit operations the PDFium API supports easily (D160). Each acts on the page in view.
    pub(super) fn pdf_edit(&mut self, op: PdfEditOp, window: &mut Window, cx: &mut Context<Self>) {
        match op {
            PdfEditOp::Attach => return self.pdf_attach(cx),
            PdfEditOp::CopyPages => return self.pdf_copy_pages(cx),
            PdfEditOp::FormFields => {
                // D170: show a real editor for the field values, not just a list of their names.
                let fields = self
                    .pdf
                    .as_ref()
                    .map(|p| p.view.form_field_values())
                    .unwrap_or_default();
                self.log.event(
                    "pdf-edit",
                    &format!(
                        "form fields: {}",
                        fields
                            .iter()
                            .map(|f| f.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                );
                let open = !self.pdf.as_ref().is_some_and(|p| p.form_open);
                let mut inputs = Vec::new();
                if open {
                    for field in &fields {
                        let name = field.name.clone();
                        let value = field.value.clone();
                        let input = cx.new(|cx| {
                            let mut box_ = TextBox::new("Form field value", window, cx);
                            box_.set_text(&value, cx);
                            box_
                        });
                        let field_name = name.clone();
                        cx.subscribe(
                            &input,
                            move |this: &mut RootView,
                                  source: Entity<TextBox>,
                                  event: &crate::textbox::TextBoxEvent,
                                  cx| {
                                if !matches!(event, crate::textbox::TextBoxEvent::Submit) {
                                    return;
                                }
                                let text = source.read(cx).text(cx);
                                this.pdf_apply_form_field(&field_name, text, cx);
                            },
                        )
                        .detach();
                        inputs.push((name, input));
                    }
                }
                if let Some(pane) = self.pdf.as_mut() {
                    pane.form_open = open;
                    pane.form_inputs = inputs;
                    pane.form_status = None;
                }
                cx.notify();
                return;
            }
            _ => {}
        }
        let edit_note_label = self.msg("pdf.edit_note");
        let Some(pane) = self.pdf.as_mut() else {
            return;
        };
        // D160: edit methods take a 1-based page; `page_size`, like render/text, is 0-based.
        let zero_based = pane.view.editing_page() as u32;
        let page = zero_based + 1;
        let (width, height) = pane.view.page_size(zero_based).unwrap_or((612.0, 792.0));
        let centered = RectF {
            x: width * 0.3,
            y: height * 0.3,
            width: width * 0.4,
            height: height * 0.2,
        };
        let result = match op {
            PdfEditOp::DeletePage => {
                if pane.view.page_count() <= 1 {
                    Err(regolith_markdown_pdf_core::PdfError::Damaged(
                        "cannot delete the only page".to_string(),
                    ))
                } else {
                    pane.view.delete_page(page)
                }
            }
            PdfEditOp::CropPage => {
                let rect = RectF {
                    x: width * 0.1,
                    y: height * 0.1,
                    width: width * 0.8,
                    height: height * 0.8,
                };
                pane.view.set_crop_box(page, rect)
            }
            PdfEditOp::AddText | PdfEditOp::AddPopup => {
                let kind = if op == PdfEditOp::AddText {
                    PdfAnnotationKind::FreeText
                } else {
                    PdfAnnotationKind::Popup
                };
                pane.view
                    .add_annotation(&NewPdfAnnotation {
                        page,
                        kind,
                        rect: centered,
                        text: Some(edit_note_label),
                        color: None,
                        link: None,
                    })
                    .map(|_| ())
            }
            PdfEditOp::AddHighlight
            | PdfEditOp::AddInk
            | PdfEditOp::AddSquare
            | PdfEditOp::AddUnderline => {
                let kind = match op {
                    PdfEditOp::AddHighlight => PdfAnnotationKind::Highlight,
                    PdfEditOp::AddInk => PdfAnnotationKind::Ink,
                    PdfEditOp::AddSquare => PdfAnnotationKind::Square,
                    _ => PdfAnnotationKind::Underline,
                };
                pane.view
                    .add_annotation(&NewPdfAnnotation {
                        page,
                        kind,
                        rect: centered,
                        text: None,
                        color: Some((255, 224, 0)),
                        link: None,
                    })
                    .map(|_| ())
            }
            PdfEditOp::DeleteAnnotation => {
                // D160: index 0 is valid when there is exactly one annotation.
                let count = pane.view.annotation_count(page);
                if count == 0 {
                    Err(regolith_markdown_pdf_core::PdfError::Damaged(
                        "no annotation to delete".to_string(),
                    ))
                } else {
                    pane.view.delete_annotation(page, (count - 1) as u32)
                }
            }
            PdfEditOp::Flatten => pane.view.flatten_annotations(page),
            PdfEditOp::Detach => {
                if pane.view.attachments().is_empty() {
                    Err(regolith_markdown_pdf_core::PdfError::Damaged(
                        "no attachment to delete".to_string(),
                    ))
                } else {
                    pane.view.delete_attachment(0)
                }
            }
            PdfEditOp::Attach | PdfEditOp::CopyPages | PdfEditOp::FormFields => unreachable!(),
        };
        // D160: the window's pictures are keyed by page and zoom, so an edit must drop them too.
        if result.is_ok() {
            pane.images.clear();
        }
        let what = match op {
            PdfEditOp::DeletePage => "delete page",
            PdfEditOp::CropPage => "crop page",
            PdfEditOp::AddText => "add free text",
            PdfEditOp::AddHighlight => "add highlight",
            PdfEditOp::AddInk => "add ink",
            PdfEditOp::AddSquare => "add square",
            PdfEditOp::AddUnderline => "add underline",
            PdfEditOp::AddPopup => "add popup",
            PdfEditOp::DeleteAnnotation => "delete annotation",
            PdfEditOp::Flatten => "flatten annotations",
            PdfEditOp::Detach => "delete attachment",
            PdfEditOp::Attach | PdfEditOp::CopyPages | PdfEditOp::FormFields => "",
        };
        self.pdf_edit_result(what, result, cx);
    }

    /// Attach a real file from disk to the open PDF (D160).
    pub(super) fn pdf_attach(&mut self, cx: &mut Context<Self>) {
        self.log.event("pdf-edit", "attach dialog opened");
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let Some(paths) = super::fileops::chosen_paths(picked.await, &this, cx) else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let Ok(bytes) = read_regular(&path, MAX_ATTACHMENT_BYTES) else {
                return;
            };
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            this.update(cx, |this, cx| {
                let result = this
                    .pdf
                    .as_mut()
                    .ok_or_else(|| {
                        regolith_markdown_pdf_core::PdfError::Damaged("no PDF is open".to_string())
                    })
                    .and_then(|pane| pane.view.add_attachment(&name, &bytes));
                this.pdf_edit_result("attach file", result, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Copy a page from another PDF into this one (D160).
    pub(super) fn pdf_copy_pages(&mut self, cx: &mut Context<Self>) {
        self.log.event("pdf-edit", "copy page dialog opened");
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let Some(paths) = super::fileops::chosen_paths(picked.await, &this, cx) else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let Ok(bytes) = read_regular(&path, MAX_ATTACHMENT_BYTES) else {
                return;
            };
            this.update(cx, |this, cx| {
                let result = this
                    .pdf
                    .as_mut()
                    .ok_or_else(|| {
                        regolith_markdown_pdf_core::PdfError::Damaged("no PDF is open".to_string())
                    })
                    .and_then(|pane| pane.view.copy_pages_from(&bytes, None, &[1]));
                this.pdf_edit_result("copy page", result, cx);
            })
            .ok();
        })
        .detach();
    }

    /// The PDF viewer pane (REQ-PDF-1): a header with zoom, fit and close, then the pages in view, or the reason the
    /// file is not open. Page pictures come from the backend's bitmaps, made once per zoom (REQ-PDF-2).
    /// Rotate the PDF page currently in view by a quarter turn and keep the edit in the open document (item 17).
    pub(super) fn rotate_pdf_page(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = self.pdf.as_mut() else {
            return;
        };
        let page = pane.view.editing_page() + 1;
        match pane.view.rotate_page(page, 90) {
            Ok(()) => {
                pane.images.clear();
                self.log
                    .event("pdf", &format!("rotated page {page} by 90°"));
                self.status = format!("Rotated page {page}");
            }
            Err(e) => {
                let reason = pdf_reason(&e);
                self.log.event("pdf", &format!("rotation failed: {reason}"));
                self.status = format!("Could not rotate page {page}: {reason}");
            }
        }
        cx.notify();
    }

    /// Write the edited PDF to a new file in the vault; the original is never overwritten (item 17).
    pub(super) fn save_pdf_copy(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = self.pdf.as_ref() else {
            return;
        };
        let stem = pane.path.stem().to_string();
        let edited = format!("{stem}-edited.pdf");
        // Write beside the original, not at the vault root: two folders with the same file
        // name must not overwrite each other's edited copy. D358: never overwrite an existing
        // edited copy either; choose `-edited-2.pdf`, `-edited-3.pdf`, … with `create_new`.
        let parent = match pane.path.parent() {
            Some(parent) => self.vault_root.join(parent.as_str()),
            None => self.vault_root.clone(),
        };
        match pane.view.save_bytes() {
            Ok(bytes) => {
                use std::io::Write;
                let mut chosen = None;
                let mut last_error = None;
                for suffix in 0..1000u32 {
                    let name = if suffix == 0 {
                        edited.clone()
                    } else {
                        format!("{stem}-edited-{}.pdf", suffix + 1)
                    };
                    let target = parent.join(&name);
                    match std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&target)
                    {
                        Ok(mut file) => match file.write_all(&bytes) {
                            Ok(()) => {
                                chosen = Some((name, target));
                                break;
                            }
                            Err(e) => {
                                let _ = std::fs::remove_file(&target);
                                last_error = Some(format!("{e}"));
                                break;
                            }
                        },
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                        Err(e) => {
                            last_error = Some(format!("{e}"));
                            break;
                        }
                    }
                }
                match (chosen, last_error) {
                    (Some((name, _target)), _) => {
                        self.log.event("pdf", &format!("saved edited copy {name}"));
                        self.status = format!("Saved {name}");
                    }
                    (None, Some(reason)) => {
                        self.log.event("pdf", &format!("save failed: {reason}"));
                        self.status = format!("Could not save {edited}: {reason}");
                    }
                    (None, None) => {
                        let reason = "too many existing edited copies".to_string();
                        self.log.event("pdf", &format!("save failed: {reason}"));
                        self.status = format!("Could not save {edited}: {reason}");
                    }
                }
            }
            Err(e) => {
                let reason = pdf_reason(&e);
                self.log
                    .event("pdf", &format!("cannot save edited PDF: {reason}"));
                self.status = format!("Could not save {edited}: {reason}");
            }
        }
        cx.notify();
    }

    /// Per-mode groups of the shared wrapped formatting bar for a PDF tab: the viewer controls
    /// (page, zoom, document/close) and the grouped edit controls, moved from the two per-pane
    /// toolbars (D171, D360). The page-number box is a direct control of the page group. The
    /// wrapped flow may split a group's items across the two rows, repeating its label.
    pub(super) fn pdf_toolbar_groups(&self, cx: &mut Context<Self>) -> Vec<ModeToolbarGroup> {
        let p = self.palette;
        let unit = self.metrics.ui_scale;
        let zoom_out_label = self.msg("pdf.zoom_out");
        let zoom_in_label = self.msg("pdf.zoom_in");
        let fit_label = self.msg("pdf.fit_width");
        let fit_page_label = self.msg("pdf.fit_page");
        let prev_page_label = self.msg("pdf.page_previous");
        let next_page_label = self.msg("pdf.page_next");
        let close_label = self.msg("pdf.close");
        let rotate_label = self.msg("pdf.rotate_page");
        let save_copy_label = self.msg("pdf.save_copy");
        let find_label = self.msg("pdf.find");
        let highlight_label = self.msg("pdf.highlight");
        let outline_label = self.msg("pdf.outline");
        let edit_labels = [
            self.msg("pdf.delete_page"),
            self.msg("pdf.crop_page"),
            self.msg("pdf.add_text"),
            self.msg("pdf.add_highlight"),
            self.msg("pdf.add_ink"),
            self.msg("pdf.add_square"),
            self.msg("pdf.add_underline"),
            self.msg("pdf.add_popup"),
            self.msg("pdf.delete_annotation"),
            self.msg("pdf.flatten"),
            self.msg("pdf.attach"),
            self.msg("pdf.detach"),
            self.msg("pdf.copy_pages"),
            self.msg("pdf.form_fields"),
        ];
        let Some((page_input, zoom_pct, fit_on, find_open, outline_open)) =
            self.pdf.as_ref().map(|pane| {
                (
                    pane.page_input.clone(),
                    format!("{:.0}%", pane.view.zoom() * 100.0),
                    pane.fit_width,
                    pane.find_open,
                    pane.outline_open,
                )
            })
        else {
            return Vec::new();
        };
        let plain = |this: &Self,
                     id: &'static str,
                     icon: &'static str,
                     label: String,
                     action: OnClick,
                     cx: &mut Context<Self>| {
            this.fill_button(
                id,
                Content::Icon(icon),
                Variant::Secondary,
                Size::Sm,
                ButtonState::default().tip(label),
                action,
                cx,
            )
        };
        let toggle = |this: &Self,
                      id: &'static str,
                      icon: &'static str,
                      label: String,
                      on: bool,
                      action: OnClick,
                      cx: &mut Context<Self>| {
            this.fill_button(
                id,
                Content::Icon(icon),
                Variant::Toggle,
                Size::Sm,
                ButtonState::on(on).tip(label),
                action,
                cx,
            )
        };
        let button = |this: &Self,
                      id: &'static str,
                      content: Content,
                      variant: Variant,
                      state: ButtonState,
                      action: OnClick,
                      cx: &mut Context<Self>| {
            this.fill_button(id, content, variant, Size::Sm, state, action, cx)
        };
        let readout = |text: String| {
            div()
                .flex_1()
                .min_w(px(0.))
                .h(px(24. * unit))
                .px(px(4. * unit))
                .flex()
                .items_center()
                .justify_center()
                .text_size(TypeRole::Row.size(&self.metrics))
                .whitespace_nowrap()
                .child(text)
                .into_any_element()
        };
        let page_box = page_input
            .map(|input| {
                div()
                    .flex_1()
                    .min_w(px(56. * unit))
                    .h(px(24. * unit))
                    .px(px(6. * unit))
                    .border_1()
                    .border_color(rgb(p.border_strong))
                    .track_focus(&input.read(cx).focus_handle(cx))
                    .focus(|s| s.border_color(rgb(p.focus)))
                    .child(input)
                    .into_any_element()
            })
            .unwrap_or_else(|| readout(String::new()));
        let page_group = vec![
            plain(
                self,
                "pdf-page-previous",
                "chevron-left",
                prev_page_label,
                act(|this, _window, cx| {
                    this.pdf_page_step(false, cx);
                }),
                cx,
            ),
            page_box,
            plain(
                self,
                "pdf-page-next",
                "chevron-right",
                next_page_label,
                act(|this, _window, cx| {
                    this.pdf_page_step(true, cx);
                }),
                cx,
            ),
        ];
        let zoom_group = vec![
            plain(
                self,
                "pdf-zoom-out",
                "minus",
                zoom_out_label,
                act(|this, _window, cx| {
                    this.pdf_zoom_out(cx);
                }),
                cx,
            ),
            readout(zoom_pct),
            plain(
                self,
                "pdf-zoom-in",
                "plus",
                zoom_in_label,
                act(|this, _window, cx| {
                    this.pdf_zoom_in(cx);
                }),
                cx,
            ),
            toggle(
                self,
                "pdf-fit-width",
                "fit-width",
                fit_label,
                fit_on,
                act(|this, _window, cx| {
                    this.pdf_fit_width(cx);
                }),
                cx,
            ),
            plain(
                self,
                "pdf-fit-page",
                "fit-page",
                fit_page_label,
                act(|this, _window, cx| {
                    this.pdf_fit_page(cx);
                }),
                cx,
            ),
        ];
        let document_group = vec![
            toggle(
                self,
                "pdf-find",
                "search",
                find_label,
                find_open,
                act(|this, window, cx| this.pdf_toggle_find(window, cx)),
                cx,
            ),
            plain(
                self,
                "pdf-highlight",
                "highlight",
                highlight_label,
                act(|this, _window, cx| this.add_pdf_highlight(cx)),
                cx,
            ),
            toggle(
                self,
                "pdf-outline",
                "outline",
                outline_label,
                outline_open,
                act(|this, _window, cx| {
                    this.log.event("pdf", "outline toggled");
                    this.toggle_pdf_outline(cx);
                }),
                cx,
            ),
            plain(
                self,
                "pdf-rotate-page",
                "rotate-right",
                rotate_label,
                act(|this, _window, cx| this.rotate_pdf_page(cx)),
                cx,
            ),
            button(
                self,
                "pdf-save-copy",
                Content::Label(save_copy_label),
                Variant::Secondary,
                ButtonState::default(),
                act(|this, _window, cx| this.save_pdf_copy(cx)),
                cx,
            ),
            button(
                self,
                "pdf-close",
                Content::Icon("close"),
                Variant::Ghost,
                ButtonState::default().tip(close_label),
                act(|this, window, cx| {
                    this.log.event("pdf", "closed the PDF tab");
                    this.pdf_close_tab(window, cx);
                }),
                cx,
            ),
        ];
        let direct = |op: PdfEditOp, id: SharedString, label: &str, cx: &mut Context<Self>| {
            self.pdf_edit_button(op, label.to_string().into(), id, cx)
        };
        let page = vec![
            direct(
                PdfEditOp::DeletePage,
                SharedString::from(format!("pdf-edit-{:?}", PdfEditOp::DeletePage)),
                &edit_labels[0],
                cx,
            ),
            self.pdf_cluster_chevron(
                PdfToolCluster::Page,
                SharedString::from(format!("pdf-tool-{:?}-more", PdfToolCluster::Page)),
                cx,
            ),
        ];
        let markup = vec![
            direct(
                PdfEditOp::AddHighlight,
                SharedString::from(format!("pdf-edit-{:?}", PdfEditOp::AddHighlight)),
                &edit_labels[3],
                cx,
            ),
            self.pdf_cluster_chevron(
                PdfToolCluster::Markup,
                SharedString::from(format!("pdf-tool-{:?}-more", PdfToolCluster::Markup)),
                cx,
            ),
        ];
        let objects = vec![
            direct(
                PdfEditOp::Flatten,
                SharedString::from(format!("pdf-edit-{:?}", PdfEditOp::Flatten)),
                &edit_labels[9],
                cx,
            ),
            self.pdf_cluster_chevron(
                PdfToolCluster::Objects,
                SharedString::from(format!("pdf-tool-{:?}-more", PdfToolCluster::Objects)),
                cx,
            ),
        ];
        let forms = vec![direct(
            PdfEditOp::FormFields,
            SharedString::from(format!("pdf-edit-{:?}", PdfEditOp::FormFields)),
            &edit_labels[13],
            cx,
        )];
        vec![
            ModeToolbarGroup {
                label_key: "pdf.group_page",
                items: page_group,
            },
            ModeToolbarGroup {
                label_key: "pdf.group_zoom",
                items: zoom_group,
            },
            ModeToolbarGroup {
                label_key: "pdf.group_document",
                items: document_group,
            },
            ModeToolbarGroup {
                label_key: "pdf.page_group",
                items: page,
            },
            ModeToolbarGroup {
                label_key: "pdf.markup_group",
                items: markup,
            },
            ModeToolbarGroup {
                label_key: "pdf.objects_group",
                items: objects,
            },
            ModeToolbarGroup {
                label_key: "pdf.form_group",
                items: forms,
            },
        ]
    }

    pub(super) fn pdf_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let dark = self.dark;
        let size = window.viewport_size();
        let password_label = self.msg("pdf.password_required");
        let wrong_label = self.msg("pdf.wrong_password");
        let failed_label = self.msg("pdf.failed");
        let field_label = self.msg("pdf.password_field");
        let hint_label = self.msg("pdf.password_hint");
        let find_none = self.msg("pdf.find_none");
        let find_next_label = self.msg("pdf.find_next");
        let find_previous_label = self.msg("pdf.find_previous");
        let find_count = self.msg("pdf.find_count");
        let find_needs_text = self.msg("pdf.find_needs_text");
        let outline_label = self.msg("pdf.outline");
        let outline_empty = self.msg("pdf.outline_empty");
        let remove_label = self.msg("pdf.annotation_delete");
        let form_hint_label = self.msg("pdf.form_hint");
        let form_set_label = self.msg("pdf.form_set");

        // SURF-6: the page-number box shows `n / N` and is editable. It is made once; its text
        // follows the page the pane is showing, except while it has the cursor (so typing is never
        // overwritten). Enter jumps to the number before the slash.
        if self
            .pdf
            .as_ref()
            .is_some_and(|pane| pane.page_input.is_none())
        {
            let (page, total) = self
                .pdf
                .as_ref()
                .map(|pane| (pane.view.current_page(), pane.view.page_count()))
                .unwrap_or((0, 0));
            let input = cx.new(|cx| TextBox::new("n / N", window, cx));
            input.update(cx, |input, cx| {
                input.set_text(&format!("{} / {}", page + 1, total), cx)
            });
            cx.subscribe(
                &input,
                |this: &mut RootView, source, event: &TextBoxEvent, cx| {
                    if matches!(event, TextBoxEvent::Submit) {
                        this.on_page_box_submit(&source, cx);
                    }
                },
            )
            .detach();
            if let Some(pane) = self.pdf.as_mut() {
                pane.page_input = Some(input);
                pane.page_input_page = page;
            }
        }
        let (current_page, page_count) = self
            .pdf
            .as_ref()
            .map(|pane| (pane.view.current_page(), pane.view.page_count()))
            .unwrap_or((0, 0));
        let sync = self.pdf.as_ref().and_then(|pane| {
            pane.page_input.clone().filter(|input| {
                pane.page_input_page != current_page && !input.read(cx).is_focused(window, cx)
            })
        });
        if let Some(input) = sync {
            let text = format!("{} / {}", current_page + 1, page_count);
            input.update(cx, |input, cx| input.set_text(&text, cx));
            if let Some(pane) = self.pdf.as_mut() {
                pane.page_input_page = current_page;
            }
        }

        // SURF-6: fit width uses the real pages area, recorded by a canvas at the end of the pages
        // column. The first frame has no measurement yet, so it uses the estimate and the page is
        // fitted on the next one. This is done before the toolbar reads the zoom, or it shows the last one.
        if let Some(pane) = self.pdf.as_mut() {
            let (area_w, area_h) = *pane.area.borrow();
            if area_w > 1.0 && area_h > 1.0 {
                pane.view.set_viewport(area_w, area_h);
                if pane.fit_width && pane.area_last != Some((area_w, area_h)) {
                    let page = pane.view.current_page();
                    pane.view.fit(page, FitMode::Width);
                    pane.area_last = Some((area_w, area_h));
                }
            } else {
                pane.view
                    .set_viewport(f32::from(size.width) * 0.7, f32::from(size.height) - 120.0);
            }
        }

        let Some(form_inputs) = self.pdf.as_ref().map(|pane| pane.form_inputs.clone()) else {
            return div().into_any_element();
        };
        let no_finds = self
            .pdf
            .as_ref()
            .is_none_or(|pane| pane.view.hits().is_empty());
        let find_previous = self.button(
            "pdf-find-previous",
            Content::Label(find_previous_label.clone()),
            Variant::Secondary,
            Size::Md,
            ButtonState::disabled(no_finds),
            act(|this, _window, cx| {
                this.log.event("pdf", "find previous");
                this.pdf_step_hit(false);
                cx.notify();
            }),
            cx,
        );
        let find_next = self.button(
            "pdf-find-next",
            Content::Label(find_next_label.clone()),
            Variant::Secondary,
            Size::Md,
            ButtonState::disabled(no_finds),
            act(|this, _window, cx| {
                this.log.event("pdf", "find next");
                this.pdf_step_hit(true);
                cx.notify();
            }),
            cx,
        );
        let form_rows: Vec<AnyElement> = form_inputs
            .iter()
            .map(|(name, input)| {
                let field_name = name.clone();
                let field_input = input.clone();
                div()
                    .id(SharedString::from(format!("pdf-form-row-{name}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(160.)).child(name.clone()))
                    .child(
                        div()
                            .w(px(260. * self.metrics.ui_scale))
                            .h(px(26. * self.metrics.ui_scale))
                            .px(px(6. * self.metrics.ui_scale))
                            .border_1()
                            .border_color(rgb(p.border_strong))
                            .track_focus(&input.read(cx).focus_handle(cx))
                            .focus(|s| s.border_color(rgb(p.focus)))
                            .child(input.clone()),
                    )
                    .child(self.button(
                        SharedString::from(format!("pdf-form-set-{name}")),
                        Content::Label(form_set_label.clone()),
                        Variant::Secondary,
                        Size::Md,
                        ButtonState::default(),
                        act(move |this, _window, cx| {
                            let text = field_input.read(cx).text(cx);
                            this.pdf_apply_form_field(&field_name, text, cx);
                        }),
                        cx,
                    ))
                    .into_any_element()
            })
            .collect();
        let Some(pane) = self.pdf.as_mut() else {
            return div().into_any_element();
        };
        // REQ-WIN-11: this window's scale factor, so a page on a HiDPI monitor is drawn sharp.
        pane.view.set_device_scale(window.scale_factor());
        // The Find bar (REQ-PDF-2): the text box, how many finds there are, and the two buttons that step through them.
        let find_bar: Option<Div> = if pane.find_open {
            pane.find.clone().map(|find| {
                let total = pane.view.hits().len();
                let current = (pane.view.current_hit_index() + 1).to_string();
                let total_text = total.to_string();
                let summary = if let Some(reason) = &pane.no_text {
                    format_message(&find_needs_text, &[("reason", reason.as_str())])
                } else if pane.view.search_query().trim().is_empty() {
                    String::new()
                } else if total == 0 {
                    find_none.clone()
                } else {
                    format_message(
                        &find_count,
                        &[
                            ("current", current.as_str()),
                            ("total", total_text.as_str()),
                        ],
                    )
                };
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px(px(12.))
                    .py(px(4.))
                    .bg(rgb(p.chrome))
                    .border_b_1()
                    .border_color(rgb(p.border_subtle))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(80. * self.metrics.ui_scale))
                            .max_w(px(360. * self.metrics.ui_scale))
                            .h(px(26. * self.metrics.ui_scale))
                            .px(px(6. * self.metrics.ui_scale))
                            .border_1()
                            .border_color(rgb(p.border_strong))
                            .track_focus(&find.read(cx).focus_handle(cx))
                            .focus(|s| s.border_color(rgb(p.focus)))
                            .child(find),
                    )
                    .child(div().flex_none().child(summary))
                    .child(find_previous)
                    .child(find_next)
            })
        } else {
            None
        };
        // D170: one text box per form field. Writing a value and pressing Enter changes the PDF in
        // memory; "Save edited copy" is the existing way to write it to a new file.
        let form_bar: Option<AnyElement> = if pane.form_open {
            let mut bar = div()
                .id("pdf-form-panel")
                .flex()
                .flex_col()
                .gap_1()
                .px(px(12.))
                .py(px(4.))
                .border_b_1()
                .border_color(rgb(p.border_subtle))
                .child(
                    div()
                        .text_color(rgb(p.muted))
                        .child(form_hint_label.clone()),
                )
                .children(form_rows);
            if let Some(status) = &pane.form_status {
                bar = bar.child(div().child(status.clone()));
            }
            Some(bar.into_any_element())
        } else {
            None
        };
        let masked = "\u{2022}".repeat(pane.password.chars().count());
        let body: AnyElement = if let Some(reason) = pane.read_error.clone() {
            div()
                .p(px(16.))
                .flex()
                .flex_col()
                .gap_2()
                .child(failed_label)
                .child(div().whitespace_normal().child(reason))
                .into_any_element()
        } else {
            match pane.view.failure().cloned() {
                Some(PdfFailure::PasswordRequired | PdfFailure::WrongPassword) => {
                    let message = if matches!(pane.view.failure(), Some(PdfFailure::WrongPassword))
                    {
                        wrong_label
                    } else {
                        password_label
                    };
                    div()
                        .p(px(16.))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(message)
                        .child(field_label)
                        .child(
                            div()
                                .px(px(8.))
                                .py(px(4.))
                                .border_1()
                                .border_color(rgb(p.border))
                                .min_w(px(240.))
                                .child(masked),
                        )
                        .child(hint_label)
                        .into_any_element()
                }
                Some(PdfFailure::Failed { reason, .. } | PdfFailure::BackendMissing { reason }) => {
                    // A load error carries a long library path; wrap it instead of letting it run
                    // past the right edge of the pane (found in the 1920x1080 review).
                    div()
                        .p(px(16.))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(failed_label)
                        .child(div().whitespace_normal().child(reason))
                        .into_any_element()
                }
                None => {
                    let visible = pane.view.visible();
                    let scale = pane.view.device_scale();
                    let zoom_percent = (pane.view.zoom() * scale * 100.0).round() as u32;
                    // The visible range carries one overscan page above the viewport, so its first page
                    // starts above the scroll position. Shift the stack up by that distance: without it,
                    // jumping to page 2 drew page 1 from its top while the status bar said "Page 2 of 2"
                    // (the overscan page was laid out at y 0 and filled the viewport).
                    let lead =
                        (pane.view.scroll_top() - pane.view.page_top(visible.start)).max(0.0);
                    let mut column = div()
                        .id("pdf-pages")
                        .flex()
                        .flex_col()
                        .items_center()
                        .overflow_y_scroll()
                        .on_scroll_wheel(cx.listener(
                            |this, ev: &ScrollWheelEvent, _window, cx| {
                                let dy = f32::from(ev.delta.pixel_delta(px(20.)).y);
                                if let Some(pane) = this.pdf.as_mut() {
                                    pane.view.scroll_by(-dy);
                                }
                                cx.notify();
                            },
                        ));
                    // The shift lives inside the scroll container so the container clips the overscan
                    // page at its own top edge; a margin on the container itself overlapped the PDF
                    // toolbar above it (seen in the targeted outline capture).
                    let mut stack = div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(PAGE_GAP))
                        .mt(px(-lead));
                    for index in visible {
                        let current = pane
                            .images
                            .get(&index)
                            .is_some_and(|d| d.zoom_percent == zoom_percent);
                        if !current
                            && let Some(bitmap) = pane.view.page_bitmap(index)
                            && let Some(image) = page_picture(&bitmap, dark)
                        {
                            pane.images.insert(
                                index,
                                PageDrawn {
                                    zoom_percent,
                                    width: bitmap.width,
                                    height: bitmap.height,
                                    image,
                                },
                            );
                        }
                        // What is laid over this page: the finds of the search (the current one stronger) and the selection.
                        let zoom = pane.view.zoom();
                        let current_hit = pane.view.current_hit_index();
                        let hit_rects: Vec<(RectF, bool)> = pane
                            .view
                            .hits()
                            .iter()
                            .enumerate()
                            .filter(|(_, hit)| hit.page == index)
                            .flat_map(|(i, hit)| {
                                hit.rects.iter().map(move |rect| (*rect, i == current_hit))
                            })
                            .collect();
                        let selection_rects = pane.view.selection_rects_on(index);
                        // Highlights kept in the sidecar, drawn under the live selection (REQ-PDF-2, D14).
                        let saved_rects: Vec<RectF> = pane
                            .annotations
                            .iter()
                            .filter(|a| a.page as usize == index + 1)
                            .flat_map(pdfannotations::annotation_rects)
                            .collect();
                        if let Some(drawn) = pane.images.get(&index) {
                            // The picture has `scale` pixels per logical unit, so it is drawn at its logical size.
                            // A very large page is drawn with fewer pixels (C6) and stretched to its size.
                            let (full_width, full_height) = pane
                                .view
                                .page_size(u32::try_from(index).unwrap_or(u32::MAX))
                                .map_or((0.0, 0.0), |(w, h)| (w * zoom, h * zoom));
                            let mut page_width = drawn.width as f32 / scale;
                            let mut page_height = drawn.height as f32 / scale;
                            if full_width > page_width + 1.0 {
                                page_width = full_width;
                                page_height = full_height;
                            }
                            let bounds_store = pane.page_bounds.clone();
                            let mut page_box = div()
                                .relative()
                                .w(px(page_width))
                                .h(px(page_height))
                                // The inverted page is black on a near-black ground; a 1px edge keeps
                                // one page from bleeding into the next (D213).
                                .border_1()
                                .border_color(rgb(p.border))
                                .child(
                                    img(drawn.image.clone())
                                        .w(px(page_width))
                                        .h(px(page_height)),
                                )
                                .child(
                                    // Records where the page is on the screen, for the mouse (the canvas is as big as the page).
                                    canvas(
                                        move |bounds, _window, _cx| {
                                            bounds_store.borrow_mut().insert(index, bounds);
                                        },
                                        |_bounds, _state, _window, _cx| {},
                                    )
                                    .absolute()
                                    .size_full(),
                                );
                            for rect in &saved_rects {
                                page_box = page_box.child(page_overlay(
                                    rect,
                                    zoom,
                                    alpha(p.warning, 0x66),
                                ));
                            }
                            for (rect, is_current) in &hit_rects {
                                // D358: search hits and saved highlights are palette tokens, not literals.
                                let colour = if *is_current {
                                    alpha(p.accent, 0xaa)
                                } else {
                                    alpha(p.info, 0x66)
                                };
                                page_box = page_box.child(page_overlay(rect, zoom, colour));
                            }
                            for rect in &selection_rects {
                                page_box =
                                    page_box.child(page_overlay(rect, zoom, alpha(p.accent, 0x66)));
                            }
                            stack = stack.child(
                                page_box
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(
                                            move |this, ev: &MouseDownEvent, _window, cx| {
                                                this.pdf_mouse_down(index, ev.position, cx);
                                            },
                                        ),
                                    )
                                    .on_mouse_move(cx.listener(
                                        move |this, ev: &MouseMoveEvent, _window, cx| {
                                            this.pdf_mouse_move(
                                                index,
                                                ev.position,
                                                ev.pressed_button == Some(MouseButton::Left),
                                                cx,
                                            );
                                        },
                                    ))
                                    .on_mouse_up(
                                        MouseButton::Left,
                                        cx.listener(move |this, ev: &MouseUpEvent, _window, cx| {
                                            this.pdf_mouse_up(index, ev.position, cx);
                                        }),
                                    ),
                            );
                        }
                    }
                    column = column.child(stack);
                    let side = if pane.outline_open {
                        let items: Vec<OutlineItem> = pane.view.outline_items();
                        let mut panel = div()
                            .w(px(220.))
                            .flex_shrink_0()
                            .p(px(8.))
                            .border_l_1()
                            .border_color(rgb(p.border_subtle))
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .child(outline_label.clone()),
                            );
                        if items.is_empty() {
                            panel = panel.child(div().py(px(3.)).child(outline_empty));
                        }
                        for (i, item) in items.into_iter().enumerate() {
                            let page = item.page;
                            let item_label = format!("{}  p.{}", item.title, page + 1);
                            panel = panel.child(
                                click_region(
                                    ("pdf-outline-item", i),
                                    act(move |this, _window, cx| this.pdf_goto_page(page, cx)),
                                    cx,
                                    focus_ring_style(p.focus, self.metrics.ui_scale),
                                )
                                .role(Role::Link)
                                .aria_label(item_label.clone())
                                .pl(px(f32::from(item.depth) * 12.0))
                                .py(px(2.))
                                .cursor_pointer()
                                .hover(move |s| s.bg(rgb(p.hover_fill)))
                                .child(item_label),
                            );
                        }
                        for (i, annotation) in pane.annotations.iter().enumerate() {
                            let id = annotation.id.clone();
                            let page = annotation.page;
                            let quote = annotation.quote.clone().unwrap_or_default();
                            panel = panel.child(
                                div()
                                    .mt(px(8.))
                                    .border_t_1()
                                    .border_color(rgb(p.border))
                                    .pt(px(6.))
                                    .child(format!("{} (p.{page})", annotation.id))
                                    .child(div().text_color(rgb(p.muted)).child(quote))
                                    .child(
                                        click_region(
                                            ("pdf-annotation-remove", i),
                                            act(move |this, _window, cx| {
                                                this.delete_pdf_annotation(id.clone(), cx)
                                            }),
                                            cx,
                                            focus_ring_style(p.focus, self.metrics.ui_scale),
                                        )
                                        .role(Role::Link)
                                        .aria_label(remove_label.clone())
                                        .cursor_pointer()
                                        .text_color(rgb(p.error))
                                        .hover(move |s| s.underline())
                                        .child(remove_label.clone()),
                                    ),
                            );
                        }
                        Some(panel)
                    } else {
                        None
                    };
                    // SURF-6: the pages area's size, recorded for the next frame's fit width. A canvas
                    // has no pointer hitbox, so it cannot swallow a click on a page. A measurement
                    // that changes asks for one more frame, so the fit follows the settled layout even
                    // when nothing else would repaint the window.
                    let area_store = pane.area.clone();
                    let pages_area = div()
                        .relative()
                        .flex_1()
                        .min_w(px(0.))
                        .child(column.size_full())
                        .child(
                            canvas(
                                move |bounds, window, _cx| {
                                    let was = *area_store.borrow();
                                    let now =
                                        (bounds.size.width.as_f32(), bounds.size.height.as_f32());
                                    *area_store.borrow_mut() = now;
                                    if was != now && now.0 > 1.0 {
                                        window.request_animation_frame();
                                    }
                                },
                                |_bounds, _state, _window, _cx| {},
                            )
                            .absolute()
                            .size_full(),
                        );
                    div()
                        .flex()
                        .flex_row()
                        .flex_1()
                        .min_h_0()
                        // A zoomed page must scroll inside its column, never push the outline and
                        // annotation column off the pane (found once the sidebar showed here, D254).
                        .min_w(px(0.))
                        .child(pages_area)
                        .children(side)
                        .into_any_element()
                }
            }
        };
        div()
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .text_color(rgb(p.text))
            .children(find_bar)
            .children(form_bar)
            .child(body)
            .into_any_element()
    }
}

/// The page number in the toolbar box (SURF-6): the part before the slash of `n / N`. Anything
/// that is not a number there is not a jump.
pub(super) fn parse_page_number(text: &str) -> Option<usize> {
    text.split('/').next()?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::parse_page_number;

    #[test]
    fn the_page_box_reads_the_number_before_the_slash() {
        assert_eq!(parse_page_number("2 / 3"), Some(2));
        assert_eq!(parse_page_number(" 12/12 "), Some(12));
        assert_eq!(parse_page_number("7"), Some(7));
        assert_eq!(parse_page_number(""), None);
        assert_eq!(parse_page_number("two / 3"), None);
    }
}
