//! The foreign-note viewer, the OCR pane and the image editor.
//!
//! All three show a file that is not a vault note and own their own editing tools; keeping them
//! together keeps the image tool state and its renderer in one place.

use std::sync::Mutex;

use super::*;

/// What the background OCR work came back with, in the order it can fail. The failure messages are
/// the errors formatted as the inline code formatted them (`{e:?}`).
enum OcrOutcome {
    /// The recognized text.
    Done(String),
    /// The models did not load.
    LoadFailed(String),
    /// The image file could not be read or decoded.
    DecodeFailed,
    /// Recognition failed.
    RecognizeFailed(String),
}

/// A picture error in words.
fn media_reason(error: &regolith_markdown_media::MediaError) -> String {
    use regolith_markdown_media::MediaError;
    match error {
        MediaError::Unsupported(what) => format!("not supported: {what}"),
        MediaError::Decode(why) => format!("the file is damaged ({why})"),
        MediaError::Encode(why) => format!("it could not be written: {why}"),
        MediaError::OutOfBounds => "the selection is outside the picture".to_string(),
    }
}

impl RootView {
    /// Open a tab that shows one read-only note reached through an ordinary file link (D172). There is no
    /// vault registry or vault browser: the link is a path on disk, like any other Markdown link.
    pub(super) fn open_foreign_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab().view == TabView::CrossVault {
            return;
        }
        self.stash_active_tab();
        let editor = self.new_tab_editor(window, cx);
        self.tabs.open(NoteTab {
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
            trail: Default::default(),
            view: TabView::CrossVault,
            collapsed: BTreeSet::new(),
        });
        cx.notify();
    }

    /// Read a linked note straight from disk and show it read-only (D151, D172). Nothing is written and the
    /// current vault's session, watcher and index are left alone.
    pub(super) fn open_foreign_note(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_foreign_tab(window, cx);
        let (text, error) = match std::fs::read_to_string(&path) {
            Ok(text) => (text, None),
            Err(e) => (
                self.msgf("crossvault.read_error", &[("error", &format!("{e}"))]),
                Some(e.to_string()),
            ),
        };
        self.log
            .event("cross-vault", &format!("opened {}", path.display()));
        self.foreign_note = Some(ForeignNoteState { path, text });
        if let Some(error) = error {
            self.status = error;
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// The read-only view of one linked note: its path and text, with no editing controls (D172).
    pub(super) fn foreign_note_pane(&mut self, _cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        if let Some(f) = self.foreign_note.as_ref() {
            div()
                .id("foreign-note-page")
                .h_full()
                .flex_1()
                .overflow_y_scroll()
                .p_6()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_size(TypeRole::PageTitle.size(&self.metrics))
                        .child(f.path.display().to_string()),
                )
                .child(
                    div()
                        .text_color(rgb(p.muted))
                        .child(self.msg("crossvault.title")),
                )
                .child(div().whitespace_normal().child(f.text.clone()))
                .into_any_element()
        } else {
            div()
                .flex_1()
                .p_6()
                .text_color(rgb(p.muted))
                .into_any_element()
        }
    }

    /// Run OCR on a vault image through the shared extract queue (item 19, D352). The two model files are
    /// supplied by the user (settings or `REGOLITH_OCR_DET`/`REGOLITH_OCR_REC`); without them the tab says
    /// where to put them. The OCR tab is opened and the `ocr run ...` line is logged here, before anything
    /// can fail; the lazily built extractor (models loaded once, PNG/JPEG/JXL decoded by the queue) runs
    /// the job on the background executor, and the result is applied (the same status, log lines and tab
    /// contents as before) when that finishes, so the window stays responsive.
    pub(super) fn run_ocr(
        &mut self,
        path: &VaultPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Logged before anything can fail, so the click itself is observable whether or not the models
        // are installed: the XTEST suite asserts this line, then asserts the result separately.
        self.log.event("ocr", &format!("run {}", path.as_str()));
        if self.tab().view != TabView::Ocr {
            self.stash_active_tab();
            let editor = self.new_tab_editor(window, cx);
            self.tabs.open(NoteTab {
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
                trail: Default::default(),
                view: TabView::Ocr,
                collapsed: BTreeSet::new(),
            });
        }
        // A new run starts with no stale result from the previous image: if it fails or has no
        // models, the pane must not keep showing another image's text and path beside the error.
        self.ocr.text.clear();
        self.ocr.path = None;
        let settings = crate::themepref::ocr_settings();
        let (Some(det), Some(rec)) = (settings.detection.clone(), settings.recognition.clone())
        else {
            self.ocr.status = self.msg("ocr.no_models");
            self.log.event("ocr", "no models configured");
            cx.notify();
            return;
        };
        // D352: one shared extractor instead of a per-click engine load + PNG-only
        // decode. The click is the enable, as the per-click path behaved
        // (`ocr_enabled` true with the shipped models' language); the queue decodes
        // PNG/JPEG/JXL and shares the session's disk cache. The extractor is built
        // once per key (vault + model files + cache cap; D352 review M4/M5) — and
        // built on the background executor below, never synchronously here: model
        // load and the PDFium dlopen stay off the UI thread. A model load failure
        // forces OCR off inside the build, so the job comes back Skipped and maps to
        // LoadFailed below, and the completion handler then forgets the cached
        // extractor so a later click retries the load instead of failing forever.
        self.ocr.status = self.msg("ocr.running");
        let cache_max_bytes = crate::themepref::extract_cache_max_bytes();
        let key = OcrExtractorKey {
            vault_root: self.vault_root.clone(),
            detection: det,
            recognition: rec,
            cache_max_bytes,
        };
        let cached = match &self.ocr.extractor {
            Some((cached_key, extractor)) if *cached_key == key => Some(extractor.clone()),
            _ => None,
        };
        let build_settings = ExtractSettings {
            ocr_enabled: true,
            languages: vec!["en".to_string()],
            detection_model: Some(key.detection.clone()),
            recognition_model: Some(key.recognition.clone()),
            cache_max_bytes,
        };
        let vault_root = self.vault_root.clone();
        let cache_dir = crate::applog::vault_cache_dir(&self.vault_root).join("extract");
        let path = path.clone();
        let job_path = path.clone();
        let completion_key = key.clone();
        cx.notify();
        let task = cx.background_executor().spawn(async move {
            use regolith_markdown_workspace::{JobOutcome, Priority, SourceKind};
            // M5: the one-time build (model load + PDFium dlopen) happens here, off
            // the UI thread. `built` carries a freshly built extractor back to the
            // completion handler, which stores it under `key` — unless the run comes
            // back LoadFailed, in which case nothing is cached (M4).
            let (extractor, built) = match cached {
                Some(extractor) => (extractor, None),
                None => {
                    match regolith_markdown_workspace::build_extractor(
                        &vault_root,
                        &cache_dir,
                        &build_settings,
                    ) {
                        Some(extractor) => {
                            let extractor = Arc::new(Mutex::new(extractor));
                            (extractor.clone(), Some((key.clone(), extractor)))
                        }
                        None => {
                            return (
                                OcrOutcome::LoadFailed("OCR models are not loaded".to_string()),
                                None,
                            );
                        }
                    }
                }
            };
            let mut extractor = extractor.lock().unwrap_or_else(|p| p.into_inner());
            extractor.enqueue(&job_path, SourceKind::Image, Priority::Opened);
            loop {
                let Some(event) = extractor.run_next() else {
                    return (OcrOutcome::DecodeFailed, built);
                };
                if event.path != job_path {
                    continue;
                }
                return (
                    match event.outcome {
                        JobOutcome::Done(_) => match extractor.text(&job_path) {
                            Some(text) => OcrOutcome::Done(text),
                            None => OcrOutcome::RecognizeFailed(
                                "the extraction produced no text".to_string(),
                            ),
                        },
                        JobOutcome::Skipped(_) => {
                            OcrOutcome::LoadFailed("OCR models are not loaded".to_string())
                        }
                        JobOutcome::Failed(error) => match error {
                            // The decoder's unsupported/damaged verdict and an unreadable
                            // file were the old DecodeFailed cases.
                            regolith_markdown_extract::ExtractError::Unsupported(_)
                            | regolith_markdown_extract::ExtractError::Io(_) => {
                                OcrOutcome::DecodeFailed
                            }
                            other => OcrOutcome::RecognizeFailed(format!("{other:?}")),
                        },
                        JobOutcome::Cancelled => OcrOutcome::DecodeFailed,
                    },
                    built,
                );
            }
        });
        cx.spawn(async move |this, cx| {
            let (outcome, built) = task.await;
            this.update(cx, |this, cx| {
                let load_failed = matches!(outcome, OcrOutcome::LoadFailed(_));
                match outcome {
                    OcrOutcome::LoadFailed(reason) => {
                        this.log.event("ocr", &format!("load failed: {reason}"));
                        this.ocr.status = reason;
                    }
                    OcrOutcome::DecodeFailed => {
                        this.ocr.status = this.msg("ocr.decode_failed");
                        this.log
                            .event("ocr", &format!("cannot decode {}", path.as_str()));
                    }
                    OcrOutcome::RecognizeFailed(reason) => {
                        this.log
                            .event("ocr", &format!("recognize failed: {reason}"));
                        this.ocr.status = reason;
                    }
                    OcrOutcome::Done(text) => {
                        this.log.event(
                            "ocr",
                            &format!("read {} characters from {}", text.len(), path.as_str()),
                        );
                        this.ocr.text = text;
                        this.ocr.status = this.msg("ocr.done");
                        this.ocr.path = Some(path);
                    }
                }
                // M4: a failed model load must not cache its forced-off extractor
                // forever — forget the entry built for this key so the next click
                // retries the load. A successful background build is stored under
                // its key for reuse.
                if load_failed {
                    if matches!(&this.ocr.extractor, Some((cached_key, _)) if *cached_key == completion_key)
                    {
                        this.ocr.extractor = None;
                    }
                } else if let Some(built) = built {
                    this.ocr.extractor = Some(built);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The OCR tab: the text of the last image and the model status (item 19).
    pub(super) fn ocr_pane(&mut self, _cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let mut view = div()
            .id("ocr-pane")
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_6()
            .child(
                div()
                    .text_size(TypeRole::PageTitle.size(&self.metrics))
                    .font_weight(TypeRole::PageTitle.weight(&self.metrics))
                    .child(self.msg("ocr.title").to_uppercase()),
            )
            .child(
                div()
                    .text_color(rgb(p.muted))
                    .child(self.ocr.status.clone()),
            );
        if let Some(path) = &self.ocr.path {
            view = view.child(
                div()
                    .text_color(rgb(p.muted))
                    .child(path.as_str().to_string()),
            );
        }
        if !self.ocr.text.is_empty() {
            view = view.child(
                div()
                    .id("ocr-result")
                    .p_4()
                    .border_1()
                    .border_color(rgb(p.border))
                    .whitespace_normal()
                    .child(self.ocr.text.clone()),
            );
        }
        view.into_any_element()
    }

    /// Open a raster attachment in the image editor (item 18). `media` has the whole pixel pipeline; the window
    /// only supplies the bytes and the controls. Edits stay in memory until **Save a copy** is pressed.
    pub(super) fn open_image_editor(
        &mut self,
        path: &VaultPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let disk = self.vault_root.join(path.as_str());
        let bytes = match read_regular(&disk, MAX_ATTACHMENT_BYTES) {
            Ok(b) => b,
            Err(e) => {
                self.report_failure("image.unreadable", path.as_str(), &e.to_string());
                cx.notify();
                return;
            }
        };
        let raster = match regolith_markdown_media::decode_picture(&bytes) {
            Ok(r) => r,
            Err(e) => {
                self.report_failure("image.unreadable", path.as_str(), &media_reason(&e));
                cx.notify();
                return;
            }
        };
        if self.tab().view == TabView::ImageEditor {
            return;
        }
        // The window has one image editor. A second tab used to show the new picture in both and drop
        // the edits of the first (D23).
        if let Some(open) = self
            .tabs
            .tabs()
            .iter()
            .find(|t| t.payload.view == TabView::ImageEditor)
            .map(|t| t.id)
        {
            if let Some(busy) = self.image_editor.as_ref().filter(|e| e.unsaved()) {
                self.status = self.msgf("image.unsaved_first", &[("name", busy.path.file_name())]);
                self.switch_tab(open, window, cx);
                cx.notify();
                return;
            }
            self.close_tab(open, window, cx);
        }
        self.stash_active_tab();
        let editor = self.new_tab_editor(window, cx);
        self.tabs.open(NoteTab {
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
            trail: Default::default(),
            view: TabView::ImageEditor,
            collapsed: BTreeSet::new(),
        });
        self.image_editor = Some(ImageEditorState {
            path: path.clone(),
            session: EditSession::new(raster),
            saved_revision: 0,
            tool: ImageTool::None,
            drag_from: None,
            points: Vec::new(),
            origin: std::rc::Rc::new(std::cell::RefCell::new((0.0, 0.0))),
            scale: 1.0,
            zoom: 1.0,
            board: std::rc::Rc::new(std::cell::RefCell::new((0.0, 0.0))),
            text_anchor: None,
            text_drag: None,
            text_input: None,
            text_size: 24.0,
            text_color: [255, 255, 255, 255],
        });
        self.log
            .event("image", &format!("editor opened {}", path.as_str()));
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Apply a transform to the current image as one undoable step (item 18), or restyle the label
    /// that is still the last step (D231).
    pub(super) fn image_editor_transform(&mut self, kind: &str, cx: &mut Context<Self>) {
        let Some(ed) = self.image_editor.as_mut() else {
            return;
        };
        if let Some(style) = kind.strip_prefix("text-") {
            match style {
                "bigger" => ed.text_size = (ed.text_size + 4.0).min(96.0),
                "smaller" => ed.text_size = (ed.text_size - 4.0).max(8.0),
                "white" => ed.text_color = [255, 255, 255, 255],
                "yellow" => ed.text_color = [255, 220, 0, 255],
                _ => return,
            }
            if let Some(anchor) = ed.text_anchor.as_mut() {
                anchor.size = ed.text_size;
                anchor.color = ed.text_color;
                anchor.redraw(&mut ed.session);
            }
            let detail = if style == "white" || style == "yellow" {
                format!("text colour {style}")
            } else {
                format!("text size {:.0}", ed.text_size)
            };
            self.log.event("image", &detail);
            cx.notify();
            return;
        }
        let (w, h) = (ed.session.current().width, ed.session.current().height);
        match kind {
            "rotate+15" => ed.session.rotate_free(15.0, [0, 0, 0, 0]),
            "rotate-15" => ed.session.rotate_free(-15.0, [0, 0, 0, 0]),
            "flip-h" => ed.session.flip(Axis::Horizontal),
            "flip-v" => ed.session.flip(Axis::Vertical),
            "half" => ed.session.resize((w / 2).max(1), (h / 2).max(1)),
            "double" => ed.session.resize(w.saturating_mul(2), h.saturating_mul(2)),
            "undo" => {
                ed.session.undo();
            }
            "redo" => {
                ed.session.redo();
            }
            "save" => {
                let out = format!("{}-edited.png", ed.path.stem());
                let dir = folder_of_image(&self.vault_root, &ed.path);
                let bytes = encode_png(ed.session.current());
                match crate::durable::write_beside_named(&dir, &out, &bytes) {
                    Ok(path) => {
                        let out = shown_name(&path);
                        ed.saved_revision = ed.session.revision();
                        self.log.event("image", &format!("saved a copy {out}"));
                        self.status = format!("Saved {out}");
                    }
                    Err(e) => {
                        let reason = format!("{e}");
                        self.log.event("image", &format!("save failed: {reason}"));
                        self.status = format!("Could not save {out}: {reason}");
                    }
                }
                cx.notify();
                return;
            }
            "save-jxl" => {
                // D148: photographs are written as JPEG XL, never as ordinary JPEG. Quality 90 is
                // libjxl's visually-lossless setting; a lossless copy is available in `media`.
                let out = format!("{}-edited.jxl", ed.path.stem());
                let dir = folder_of_image(&self.vault_root, &ed.path);
                match encode_jpegxl(ed.session.current(), 90) {
                    Ok(bytes) => match crate::durable::write_beside_named(&dir, &out, &bytes) {
                        Ok(path) => {
                            let out = shown_name(&path);
                            ed.saved_revision = ed.session.revision();
                            self.log
                                .event("image", &format!("saved a JPEG XL copy {out}"));
                            self.status = format!("Saved {out}");
                        }
                        Err(e) => {
                            let reason = format!("{e}");
                            self.log
                                .event("image", &format!("JPEG XL save failed: {reason}"));
                            self.status = format!("Could not save {out}: {reason}");
                        }
                    },
                    Err(e) => {
                        let reason = media_reason(&e);
                        self.log
                            .event("image", &format!("JPEG XL encode failed: {reason}"));
                        self.status = format!("Could not save {out}: {reason}");
                    }
                }
                cx.notify();
                return;
            }
            "replace" => {
                let path = ed.path.clone();
                // Acknowledge the click before the snapshot and write: the replacement can take
                // longer than the harness's click-retry window on a loaded machine, and the capture
                // waits for the completion line below (D233).
                self.log
                    .event("image", &format!("replacing {}", path.as_str()));
                let disk = self.vault_root.join(path.as_str());
                let new = read_regular(&disk, MAX_ATTACHMENT_BYTES)
                    .map_err(|e| e.to_string())
                    .and_then(|old| {
                        let new = regolith_markdown_media::encode_like(&old, ed.session.current())
                            .map_err(|e| media_reason(&e))?;
                        // Version history may be off, so the old picture goes to the trash first, under
                        // a name that is free: it can then be restored beside the new one.
                        let name = path.as_str();
                        let kept = match name.rsplit_once('.') {
                            Some((stem, ext)) => format!("{stem} before edit.{ext}"),
                            None => format!("{name} before edit"),
                        };
                        crate::trash::trash_file(&self.vault_root, &kept, &old, now_secs())
                            .map_err(|e| e.to_string())?;
                        self.log
                            .event("trash", &format!("kept the old picture as {kept}"));
                        Ok(new)
                    });
                let bytes = match new {
                    Ok(bytes) => bytes,
                    Err(reason) => {
                        self.log
                            .event("image", &format!("replace refused: {reason}"));
                        self.status = format!("Could not replace {}: {reason}", path.as_str());
                        cx.notify();
                        return;
                    }
                };
                let revision = ed.session.revision();
                match self.with_session(|s| s.replace_image(&path, &bytes)) {
                    Some(Ok(())) => {
                        if let Some(ed) = self.image_editor.as_mut() {
                            ed.saved_revision = revision;
                        }
                        self.refresh_trash_state();
                        self.log
                            .event("image", &format!("replaced {}", path.as_str()));
                        self.status = format!(
                            "Replaced {}; the old picture is in the trash",
                            path.as_str()
                        );
                    }
                    Some(Err(e)) => {
                        let reason = self.failure_text(&e);
                        self.log
                            .event("image", &format!("replace refused: {reason}"));
                        self.status = format!("Could not replace {}: {reason}", path.as_str());
                    }
                    None => {
                        self.log.event("image", "replace refused: no session");
                        self.status = "Could not replace the image: no vault is open".to_string();
                    }
                }
                cx.notify();
                return;
            }
            _ => return,
        }
        // Every other operation ends the label's editable step: its base is no longer the image
        // before it.
        ed.text_anchor = None;
        ed.text_drag = None;
        self.log.event("image", &format!("applied {kind}"));
        cx.notify();
    }

    /// Choose the active drawing tool (item 18). The text tool also gets its label box, focused so
    /// typing goes into it rather than into the note behind the tab.
    pub(super) fn image_editor_tool(
        &mut self,
        tool: ImageTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ed) = self.image_editor.as_mut() else {
            return;
        };
        ed.tool = tool;
        ed.drag_from = None;
        ed.points.clear();
        ed.text_drag = None;
        if tool == ImageTool::Text {
            let input = match ed.text_input.as_ref() {
                Some(input) => input.clone(),
                None => {
                    let input =
                        cx.new(|cx| crate::textbox::TextBox::new("Annotation text", window, cx));
                    ed.text_input = Some(input.clone());
                    input
                }
            };
            input.update(cx, |box_, cx| box_.focus(window, cx));
        }
        self.log.event("image", &format!("tool {:?}", tool));
        cx.notify();
    }

    /// Turn a window point into a raster pixel using the origin and scale captured by the canvas each frame.
    pub(super) fn image_point(&self, at: (f32, f32)) -> (f32, f32) {
        let Some(ed) = self.image_editor.as_ref() else {
            return (0.0, 0.0);
        };
        let (ox, oy) = *ed.origin.borrow();
        let s = ed.scale.max(0.001);
        ((at.0 - ox) / s, (at.1 - oy) / s)
    }

    /// A press on the image starts a stroke or a shape, selects a placed label, or places a new one
    /// (item 18, D231).
    pub(super) fn image_editor_down(&mut self, at: (f32, f32), cx: &mut Context<Self>) {
        let p = self.image_point(at);
        let Some(ed) = self.image_editor.as_mut() else {
            return;
        };
        if ed.tool == ImageTool::None {
            return;
        }
        let (w, h) = (
            ed.session.current().width as f32,
            ed.session.current().height as f32,
        );
        let p = (p.0.clamp(0.0, w), p.1.clamp(0.0, h));
        if ed.tool == ImageTool::Text {
            if let Some(anchor) = ed.text_anchor.as_ref()
                && anchor.contains(p)
            {
                ed.text_drag = Some((p.0 - anchor.at.0, p.1 - anchor.at.1));
                self.log.event("image", "selected text");
                cx.notify();
                return;
            }
            let text = ed
                .text_input
                .as_ref()
                .map(|input| input.read(cx).text(cx))
                .unwrap_or_default();
            if text.trim().is_empty() {
                self.log.event("image", "no text to place");
                return;
            }
            let anchor = TextAnchor {
                base: ed.session.current().clone(),
                text,
                at: p,
                size: ed.text_size,
                color: ed.text_color,
            };
            ed.session.annotate(&[anchor.annotation()]);
            ed.text_anchor = Some(anchor);
            ed.text_drag = None;
            self.log.event("image", "placed text");
            cx.notify();
            return;
        }
        if matches!(ed.tool, ImageTool::Pen | ImageTool::Highlighter) {
            ed.points.push(p);
        } else {
            ed.drag_from = Some(p);
        }
        cx.notify();
    }

    /// Finish a stroke or shape as one undoable annotation, or end a label drag (item 18, D231).
    pub(super) fn image_editor_up(&mut self, at: (f32, f32), cx: &mut Context<Self>) {
        let p = self.image_point(at);
        let Some(ed) = self.image_editor.as_mut() else {
            return;
        };
        let (w, h) = (
            ed.session.current().width as f32,
            ed.session.current().height as f32,
        );
        let end = (p.0.clamp(0.0, w), p.1.clamp(0.0, h));
        if ed.tool == ImageTool::Text {
            if ed.text_drag.take().is_some() {
                self.log.event("image", "moved text");
            }
            cx.notify();
            return;
        }
        let color: ImagePixel = [0, 220, 80, 255]; // green: visible on the red/blue test swatch
        let annotation = match ed.tool {
            ImageTool::Line => ed.drag_from.map(|from| ImageAnnotation::Line {
                from,
                to: end,
                width: 2.0,
                color,
            }),
            ImageTool::Rectangle => ed.drag_from.map(|from| ImageAnnotation::Rectangle {
                rect: ImageRect {
                    x: from.0.min(end.0).max(0.0) as u32,
                    y: from.1.min(end.1).max(0.0) as u32,
                    width: (end.0 - from.0).abs().max(1.0) as u32,
                    height: (end.1 - from.1).abs().max(1.0) as u32,
                },
                width: 2.0,
                color,
            }),
            ImageTool::Ellipse => ed.drag_from.map(|from| ImageAnnotation::Ellipse {
                rect: ImageRect {
                    x: from.0.min(end.0).max(0.0) as u32,
                    y: from.1.min(end.1).max(0.0) as u32,
                    width: (end.0 - from.0).abs().max(1.0) as u32,
                    height: (end.1 - from.1).abs().max(1.0) as u32,
                },
                width: 2.0,
                color,
            }),
            ImageTool::Soften => ed.drag_from.map(|from| {
                regolith_markdown_media::soften_region(
                    ImageRect {
                        x: from.0.min(end.0).max(0.0) as u32,
                        y: from.1.min(end.1).max(0.0) as u32,
                        width: (end.0 - from.0).abs().max(1.0) as u32,
                        height: (end.1 - from.1).abs().max(1.0) as u32,
                    },
                    3,
                )
            }),
            ImageTool::Pixelate => ed.drag_from.map(|from| ImageAnnotation::Pixelate {
                rect: ImageRect {
                    x: from.0.min(end.0).max(0.0) as u32,
                    y: from.1.min(end.1).max(0.0) as u32,
                    width: (end.0 - from.0).abs().max(1.0) as u32,
                    height: (end.1 - from.1).abs().max(1.0) as u32,
                },
                block: 4,
            }),
            ImageTool::Marker => Some(ImageAnnotation::Marker {
                center: end,
                number: 1,
                radius: 8.0,
                color,
            }),
            ImageTool::Pen => {
                if ed.points.len() >= 2 {
                    Some(ImageAnnotation::Pen {
                        points: std::mem::take(&mut ed.points),
                        width: 2.0,
                        color,
                    })
                } else {
                    ed.points.clear();
                    None
                }
            }
            ImageTool::Highlighter => {
                if ed.points.len() >= 2 {
                    Some(ImageAnnotation::Highlighter {
                        points: std::mem::take(&mut ed.points),
                        width: 8.0,
                        color: [255, 220, 0, 100],
                    })
                } else {
                    ed.points.clear();
                    None
                }
            }
            ImageTool::None | ImageTool::Text => None,
        };
        ed.drag_from = None;
        if let Some(annotation) = annotation {
            ed.session.annotate(&[annotation]);
            // Drawing after placing a label makes the label part of an older step.
            ed.text_anchor = None;
            ed.text_drag = None;
            self.log.event("image", &format!("drew {:?}", ed.tool));
        }
        cx.notify();
    }

    /// The image editor tab: a toolbar of real operations and the current raster drawn as a PNG (item 18).
    pub(super) fn image_editor_pane(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        // SURF-7: the default zoom is fit, capped at 400 %. The board's size comes from the previous
        // frame (recorded by the canvas below), so the first frame draws at 100 % and the next fits.
        if let Some(ed) = self.image_editor.as_mut() {
            let (bw, bh) = *ed.board.borrow();
            let (rw, rh) = {
                let raster = ed.session.current();
                (raster.width, raster.height)
            };
            let zoom = image_fit_zoom(rw, rh, bw, bh);
            ed.zoom = zoom;
            // One raster pixel is `zoom` screen pixels, and `image_point` divides by this.
            ed.scale = zoom;
        }
        let Some(ed) = self.image_editor.as_ref() else {
            return div()
                .flex_1()
                .p_6()
                .child(self.msg("image.none_open"))
                .into_any_element();
        };
        let raster = ed.session.current();
        let (rw, rh) = (raster.width, raster.height);
        let zoom = ed.zoom;
        let display_w = (rw as f32 * zoom).max(1.0);
        let display_h = (rh as f32 * zoom).max(1.0);
        let scale = zoom;
        let origin = ed.origin.clone();
        let bytes = std::sync::Arc::new(Image::from_bytes(ImageFormat::Png, encode_png(raster)));
        let tool = ed.tool;
        // A debug name is not a label: show the tool the user picked, and nothing when none is picked.
        let tool_label = match tool {
            ImageTool::None => None,
            ImageTool::Line => Some(self.msg("image.line")),
            ImageTool::Rectangle => Some(self.msg("image.rectangle")),
            ImageTool::Ellipse => Some(self.msg("image.ellipse")),
            ImageTool::Pen => Some(self.msg("image.pen")),
            ImageTool::Highlighter => Some(self.msg("image.highlighter")),
            ImageTool::Soften => Some(self.msg("image.soften")),
            ImageTool::Pixelate => Some(self.msg("image.pixelate")),
            ImageTool::Marker => Some(self.msg("image.marker")),
            ImageTool::Text => Some(self.msg("image.text")),
        };
        let name = ed.path.file_name().to_string();
        let mut button =
            |id: &'static str, icon: Option<&'static str>, label: String, action: ImageAction| {
                let on = matches!(action, ImageAction::Tool(t) if t == tool);
                self.button(
                    id,
                    icon.map_or_else(|| Content::Label(label.clone()), Content::Icon),
                    if matches!(action, ImageAction::Tool(_)) {
                        Variant::Toggle
                    } else {
                        Variant::Secondary
                    },
                    Size::Md,
                    if icon.is_some() {
                        ButtonState::on(on).tip(label)
                    } else {
                        ButtonState::on(on)
                    },
                    act(move |this, window, cx| match action {
                        ImageAction::Transform(k) => this.image_editor_transform(k, cx),
                        ImageAction::Tool(t) => this.image_editor_tool(t, window, cx),
                    }),
                    cx,
                )
                .into_any_element()
            };
        let change = vec![
            button(
                "img-rot-l",
                Some("rotate-left"),
                self.msg("image.rotate_left"),
                ImageAction::Transform("rotate-15"),
            ),
            button(
                "img-rot-r",
                Some("rotate-right"),
                self.msg("image.rotate_right"),
                ImageAction::Transform("rotate+15"),
            ),
            button(
                "img-flip-h",
                Some("flip-h"),
                self.msg("image.flip_h"),
                ImageAction::Transform("flip-h"),
            ),
            button(
                "img-flip-v",
                Some("flip-v"),
                self.msg("image.flip_v"),
                ImageAction::Transform("flip-v"),
            ),
            button(
                "img-half",
                Some("shrink"),
                self.msg("image.half"),
                ImageAction::Transform("half"),
            ),
            button(
                "img-double",
                Some("enlarge"),
                self.msg("image.double"),
                ImageAction::Transform("double"),
            ),
        ];
        let draw = vec![
            button(
                "img-line",
                Some("line"),
                self.msg("image.line"),
                ImageAction::Tool(ImageTool::Line),
            ),
            button(
                "img-rect",
                Some("rectangle"),
                self.msg("image.rectangle"),
                ImageAction::Tool(ImageTool::Rectangle),
            ),
            button(
                "img-ellipse",
                Some("ellipse"),
                self.msg("image.ellipse"),
                ImageAction::Tool(ImageTool::Ellipse),
            ),
            button(
                "img-pen",
                Some("pen"),
                self.msg("image.pen"),
                ImageAction::Tool(ImageTool::Pen),
            ),
            button(
                "img-highlight",
                Some("highlight"),
                self.msg("image.highlighter"),
                ImageAction::Tool(ImageTool::Highlighter),
            ),
            button(
                "img-marker",
                Some("marker"),
                self.msg("image.marker"),
                ImageAction::Tool(ImageTool::Marker),
            ),
            button(
                "img-text",
                Some("text"),
                self.msg("image.text"),
                ImageAction::Tool(ImageTool::Text),
            ),
        ];
        let hide = vec![
            button(
                "img-soften",
                Some("soften"),
                self.msg("image.soften"),
                ImageAction::Tool(ImageTool::Soften),
            ),
            button(
                "img-pixelate",
                Some("pixelate"),
                self.msg("image.pixelate"),
                ImageAction::Tool(ImageTool::Pixelate),
            ),
        ];
        let history = vec![
            button(
                "img-undo",
                Some("undo"),
                self.msg("image.undo"),
                ImageAction::Transform("undo"),
            ),
            button(
                "img-redo",
                Some("redo"),
                self.msg("image.redo"),
                ImageAction::Transform("redo"),
            ),
        ];
        let file = vec![
            button(
                "img-save",
                None,
                self.msg("image.save_copy"),
                ImageAction::Transform("save"),
            ),
            button(
                "img-save-jxl",
                None,
                self.msg("image.save_jxl"),
                ImageAction::Transform("save-jxl"),
            ),
            button(
                "img-replace",
                None,
                self.msg("image.replace"),
                ImageAction::Transform("replace"),
            ),
        ];
        let bar = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_end()
            .gap_y(px(4.))
            .px(px(8.))
            .pt(px(4.))
            .pb(px(6.))
            .bg(rgb(p.chrome))
            .border_b_1()
            .border_color(rgb(p.border_subtle))
            .child(self.toolbar_group(&self.msg("image.group_change"), change, false))
            .child(self.toolbar_group(&self.msg("image.group_draw"), draw, true))
            .child(self.toolbar_group(&self.msg("image.group_hide"), hide, true))
            .child(
                self.toolbar_group(&self.msg("image.group_history"), history, true)
                    .mr(self.metrics.space(3)),
            )
            .child(self.toolbar_group(&self.msg("image.group_file"), file, false));
        // The label's own controls get a row of their own, so choosing the text tool never re-wraps
        // the toolbar above and moves the measured buttons.
        let style_row: Option<AnyElement> = if tool == ImageTool::Text {
            let mut row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .px(px(12.))
                .py(px(4.))
                .bg(rgb(p.chrome))
                .border_b_1()
                .border_color(rgb(p.border));
            row = row
                .child(button(
                    "img-text-bigger",
                    None,
                    self.msg("image.text_bigger"),
                    ImageAction::Transform("text-bigger"),
                ))
                .child(button(
                    "img-text-smaller",
                    None,
                    self.msg("image.text_smaller"),
                    ImageAction::Transform("text-smaller"),
                ))
                .child(button(
                    "img-text-white",
                    None,
                    self.msg("image.text_white"),
                    ImageAction::Transform("text-white"),
                ))
                .child(button(
                    "img-text-yellow",
                    None,
                    self.msg("image.text_yellow"),
                    ImageAction::Transform("text-yellow"),
                ));
            if let Some(input) = ed.text_input.as_ref() {
                row = row.child(self.find_box(input.clone(), cx));
            }
            Some(row.into_any_element())
        } else {
            None
        };
        // `scale` is captured by value: the canvas records where the image starts so clicks map to pixels.
        let paint_canvas = canvas(
            move |bounds, _window, _cx| {
                *origin.borrow_mut() = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
                scale
            },
            move |_bounds, scale, _window, _cx| {
                let _ = scale;
            },
        )
        .absolute()
        .size_full();
        // SURF-7: the board's size, recorded for the next frame's fit zoom. A measurement that
        // changes asks for one more frame, so a newly opened image is fitted even when nothing
        // else would repaint the window.
        let board_store = ed.board.clone();
        let board_canvas = canvas(
            move |bounds, window, _cx| {
                let was = *board_store.borrow();
                let now = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
                *board_store.borrow_mut() = now;
                if was != now && now.0 > 1.0 {
                    window.request_animation_frame();
                }
            },
            |_bounds, _state, _window, _cx| {},
        )
        .absolute()
        .size_full();
        let board = div()
            .id("image-board")
            .relative()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .child(board_canvas)
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _window, cx| {
                let p = this.image_point(window_point(ev.position));
                let Some(ed) = this.image_editor.as_mut() else {
                    return;
                };
                if ed.tool == ImageTool::Text {
                    if let (Some(drag), Some(anchor)) = (ed.text_drag, ed.text_anchor.as_mut()) {
                        anchor.at = (p.0 - drag.0, p.1 - drag.1);
                        anchor.redraw(&mut ed.session);
                        cx.notify();
                    }
                    return;
                }
                if matches!(ed.tool, ImageTool::Pen | ImageTool::Highlighter)
                    && !ed.points.is_empty()
                {
                    ed.points.push(p);
                    cx.notify();
                }
            }))
            .child(
                div()
                    .relative()
                    .w(px(display_w))
                    .h(px(display_h))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                            this.image_editor_down(window_point(ev.position), cx);
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseUpEvent, _window, cx| {
                            this.image_editor_up(window_point(ev.position), cx);
                        }),
                    )
                    .child(paint_canvas)
                    .child(img(bytes).size_full().object_fit(ObjectFit::Fill)),
            );
        let mut column = div().flex().flex_col().size_full().child(bar);
        if let Some(row) = style_row {
            column = column.child(row);
        }
        column = column
            .child(
                div()
                    .px(px(12.))
                    .py(px(4.))
                    .text_size(TypeRole::Caption.size(&self.metrics))
                    .text_color(rgb(p.muted))
                    .child(match tool_label {
                        Some(tool) => format!("{name} · {tool}"),
                        None => name,
                    }),
            )
            .child(board);
        column.into_any_element()
    }
}

/// The image editor's largest zoom (SURF-7: never above 400 %).
pub(super) const MAX_IMAGE_ZOOM: f32 = 4.0;

/// The zoom that fits a `width`x`height` image into a `board_w`x`board_h` area: the smaller ratio,
/// floored at 1 % and capped at [`MAX_IMAGE_ZOOM`]. `1.0` until the board has been measured.
fn image_fit_zoom(width: u32, height: u32, board_w: f32, board_h: f32) -> f32 {
    if width == 0 || height == 0 || board_w <= 1.0 || board_h <= 1.0 {
        return 1.0;
    }
    (board_w / width as f32)
        .min(board_h / height as f32)
        .clamp(0.01, MAX_IMAGE_ZOOM)
}

/// The file name of a path, for a message.
fn shown_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The folder on disk that holds a vault image.
pub(super) fn folder_of_image(root: &Path, path: &VaultPath) -> PathBuf {
    match path.parent() {
        Some(parent) => root.join(parent.as_str()),
        None => root.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_IMAGE_ZOOM, image_fit_zoom};

    #[test]
    fn a_new_image_fits_the_board_and_never_goes_above_400_percent() {
        // SURF-7: fit is the default; 1000x500 in an 800x800 board is 80 %.
        assert!((image_fit_zoom(1000, 500, 800.0, 800.0) - 0.8).abs() < 1e-6);
        // The short side decides: 1000x200 is 80 % by width, 400 % by height.
        assert!((image_fit_zoom(1000, 200, 800.0, 800.0) - 0.8).abs() < 1e-6);
        // A tiny image is not blown up past 400 % (the plan's ceiling).
        assert_eq!(image_fit_zoom(40, 40, 800.0, 800.0), MAX_IMAGE_ZOOM);
        // Before the board is measured there is nothing to fit to: 100 %.
        assert_eq!(image_fit_zoom(40, 40, 0.0, 0.0), 1.0);
    }
}
