//! The PDF viewer's state, headless (REQ-PDF-1, REQ-PDF-2). It talks only to the `pdf-core` traits: a
//! [`PdfBackend`] opens the bytes, and the [`PdfDocument`] it returns renders pages and answers outline, text and
//! link questions. Nothing here names a renderer, so the backend can change without touching the viewer (D7, D56).
//! The window draws what [`PdfView`] says: which pages are visible, at what zoom, and what the failure was.

use std::collections::HashMap;
use std::ops::Range;

use regolith_markdown_pdf_core::{
    FitMode, NewPdfAnnotation, PageCache, PageImage, PageKey, PageLink, PdfAttachment, PdfBackend,
    PdfDocument, PdfError, PdfFormFieldValue, RectF, TextRun, caret_at_point, find_in_text_layer,
    fit_zoom, link_at_point, new_page_cache, selected_text as text_of_range, selection_rects,
    visible_pages,
};

/// The vertical gap between pages, in zoomed layout units `[A]`.
pub const PAGE_GAP: f32 = 12.0;
/// Pages drawn above and below the visible range, so a short scroll shows no blank page `[A]`.
pub const OVERSCAN: usize = 1;
/// The smallest and largest zoom the viewer allows, as factors of 100 % `[A]`.
pub const MIN_ZOOM: f32 = 0.25;
/// See [`MIN_ZOOM`].
pub const MAX_ZOOM: f32 = 4.0;
/// How much one zoom step changes the zoom `[A]`.
pub const ZOOM_STEP: f32 = 1.25;
/// The page cache's capacity, in bytes of RGBA `[A]`. Pages outside the cache are rendered again when they scroll back.
pub const CACHE_BYTES: usize = 256 * 1024 * 1024;
/// The margin around a fitted page, in layout units (SURF-6): fit width and fit page leave this much
/// space on each side, so the page never touches the pane's edge.
pub const PAGE_MARGIN: f32 = 16.0;

/// Why a file is not open (REQ-PDF-1). A password prompt is not a failure that offers the system viewer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PdfFailure {
    /// The file is encrypted and needs a password.
    PasswordRequired,
    /// The password given is wrong.
    WrongPassword,
    /// The required PDF engine is missing, so the app is broken for PDFs. This is not a file problem
    /// and there is no other backend to fall back to (D159).
    BackendMissing { reason: String },
    /// The file cannot be shown. The reason is a sentence for the user, and `system_viewer` says whether to offer
    /// "open in system viewer" next to it.
    Failed { reason: String, system_viewer: bool },
}

impl PdfFailure {
    fn from_error(e: &PdfError) -> PdfFailure {
        match e {
            PdfError::PasswordRequired => PdfFailure::PasswordRequired,
            PdfError::WrongPassword => PdfFailure::WrongPassword,
            other => PdfFailure::Failed {
                reason: other.reason(),
                system_viewer: other.offer_system_viewer(),
            },
        }
    }
}

/// The state of one open PDF: the document, its layout, and its pages in the cache.
/// One place a search found its text (REQ-PDF-2): the page (from 0), the characters of that page's text, and the
/// rectangles to colour, in points from the top left of the page.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfHit {
    pub page: usize,
    pub range: Range<usize>,
    pub rects: Vec<RectF>,
}

/// A selection on one page, as the caret positions where it was started and where it is now (REQ-PDF-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PdfSelection {
    page: usize,
    anchor: usize,
    caret: usize,
}

pub struct PdfView {
    doc: Option<Box<dyn PdfDocument>>,
    /// The text of each page that has been asked for, kept so a drag does not read the page again (REQ-PDF-2).
    texts: HashMap<usize, Vec<TextRun>>,
    /// The links of each page that has been asked for.
    links: HashMap<usize, Vec<PageLink>>,
    /// The last search: its text, what it found in page order, and which find is the current one.
    query: String,
    hits: Vec<PdfHit>,
    current: usize,
    selection: Option<PdfSelection>,
    /// Page sizes in points, at 100 %.
    sizes: Vec<(f32, f32)>,
    zoom: f32,
    scroll_top: f32,
    /// The page last jumped to and the scroll position it gave. It stays the current page until the view moves.
    jumped: Option<(usize, f32)>,
    viewport: (f32, f32),
    cache: Box<dyn PageCache>,
    failure: Option<PdfFailure>,
    /// The window's scale factor (REQ-WIN-11): pages are rasterised at zoom times this, so they stay sharp on a
    /// HiDPI monitor, and the window draws them at their logical size.
    device_scale: f32,
}

impl PdfView {
    /// Opens `bytes` with `backend`. A failure is kept, not returned, so the window can show it in the pane.
    pub fn open(backend: &dyn PdfBackend, bytes: &[u8], password: Option<&str>) -> PdfView {
        let mut view = PdfView {
            doc: None,
            texts: HashMap::new(),
            links: HashMap::new(),
            query: String::new(),
            hits: Vec::new(),
            current: 0,
            selection: None,
            sizes: Vec::new(),
            zoom: 1.0,
            scroll_top: 0.0,
            jumped: None,
            viewport: (0.0, 0.0),
            cache: new_page_cache(CACHE_BYTES),
            failure: None,
            device_scale: 1.0,
        };
        match backend.open(bytes, password) {
            Ok(doc) => {
                view.sizes = (0..doc.page_count() as u32)
                    .map(|page| doc.page_size(page).unwrap_or((612.0, 792.0)))
                    .collect();
                view.doc = Some(doc);
            }
            Err(e) => view.failure = Some(PdfFailure::from_error(&e)),
        }
        view
    }

    /// A view for a missing PDF engine. No file is opened and no other backend is used: the app is
    /// broken for PDFs and says so plainly (D159).
    pub fn broken(reason: &str) -> PdfView {
        let mut view = Self::open_no_backend();
        view.failure = Some(PdfFailure::BackendMissing {
            reason: format!(
                "This app is broken: the required PDF engine could not be loaded ({reason}). PDFs cannot be opened."
            ),
        });
        view
    }

    fn open_no_backend() -> PdfView {
        PdfView {
            doc: None,
            texts: HashMap::new(),
            links: HashMap::new(),
            query: String::new(),
            hits: Vec::new(),
            current: 0,
            selection: None,
            sizes: Vec::new(),
            zoom: 1.0,
            scroll_top: 0.0,
            jumped: None,
            viewport: (0.0, 0.0),
            cache: new_page_cache(CACHE_BYTES),
            failure: None,
            device_scale: 1.0,
        }
    }

    /// Why the file is not open, or `None` when it is open.
    pub fn failure(&self) -> Option<&PdfFailure> {
        self.failure.as_ref()
    }

    /// Sets the scale factor of the window the pages are drawn in, clamped to 0.5 to 4. Changing it changes the
    /// raster, so the cache keys it through the zoom.
    pub fn set_device_scale(&mut self, scale: f32) {
        self.device_scale = scale.clamp(0.5, 4.0);
    }

    /// The scale factor the pages are rasterised at (REQ-WIN-11).
    pub fn device_scale(&self) -> f32 {
        self.device_scale
    }

    /// The page a page-edit action acts on (item 17): the one the page counter names.
    pub fn editing_page(&self) -> usize {
        self.current_page()
    }

    /// The page the person is looking at, from 0: the one just jumped to, or else the first that shows the largest
    /// part of itself (of the viewport, for a page taller than that). Unlike [`PdfView::visible`], this ignores the
    /// overscan used for drawing. The page at the top edge alone is not enough: at the end of a document in a tall
    /// window it can be a sliver of the page before, and a page edit would then hit the wrong page (0.5.5).
    pub fn current_page(&self) -> usize {
        if let Some((page, at)) = self.jumped
            && at == self.scroll_top
            && page < self.sizes.len()
        {
            return page;
        }
        let bottom = self.scroll_top + self.viewport.1;
        let (mut top, mut best, mut most) = (0.0, 0, 0.0);
        for (page, height) in self.page_heights().into_iter().enumerate() {
            let seen = (bottom.min(top + height) - self.scroll_top.max(top)).max(0.0);
            let share = seen / height.min(self.viewport.1).max(1.0);
            if share > most + 0.001 {
                (best, most) = (page, share);
            }
            top += height + PAGE_GAP;
        }
        best
    }

    /// Scrolls to the top of `page`, or as near as the end of the document allows, and makes it the current page.
    pub fn go_to_page(&mut self, page: usize) {
        self.scroll_by(self.page_top(page) - self.scroll_top);
        self.jumped = Some((page, self.scroll_top));
    }

    /// Rotate a 1-based page, then drop every cached bitmap and text run for the document so the next frame
    /// renders the new orientation (item 17, D160).
    pub fn rotate_page(&mut self, page: usize, degrees: i32) -> Result<(), PdfError> {
        let Some(doc) = self.doc.as_mut() else {
            return Err(PdfError::Damaged("no PDF is open".to_string()));
        };
        doc.rotate_page(page as u32, degrees)?;
        if let Some(size) = self.sizes.get_mut(page.saturating_sub(1))
            && degrees.rem_euclid(180) == 90
        {
            *size = (size.1, size.0);
        }
        self.texts.clear();
        self.links.clear();
        self.cache = new_page_cache(crate::pdfview::CACHE_BYTES);
        Ok(())
    }

    /// The edited document as bytes, to save as a new file in the vault (item 17).
    pub fn save_bytes(&self) -> Result<Vec<u8>, PdfError> {
        self.doc
            .as_ref()
            .ok_or_else(|| PdfError::Damaged("no PDF is open".to_string()))?
            .save_bytes()
    }

    /// Read the document again after an edit and drop every cache that describes the old file (item 17).
    fn after_edit(&mut self) -> Result<(), PdfError> {
        let doc = self
            .doc
            .as_ref()
            .ok_or_else(|| PdfError::Damaged("no PDF is open".to_string()))?;
        self.sizes = (0..doc.page_count() as u32)
            .map(|page| doc.page_size(page).unwrap_or((612.0, 792.0)))
            .collect();
        self.texts.clear();
        self.links.clear();
        self.query.clear();
        self.hits.clear();
        self.current = 0;
        self.cache = new_page_cache(CACHE_BYTES);
        Ok(())
    }

    /// Delete a 1-based page (item 17, D160).
    pub fn delete_page(&mut self, page: u32) -> Result<(), PdfError> {
        self.doc
            .as_mut()
            .ok_or_else(|| PdfError::Damaged("no PDF is open".to_string()))?
            .delete_page(page)?;
        self.after_edit()
    }

    /// Change a page's crop box (item 17, D160).
    pub fn set_crop_box(&mut self, page: u32, rect: RectF) -> Result<(), PdfError> {
        self.doc
            .as_mut()
            .ok_or_else(|| PdfError::Damaged("no PDF is open".to_string()))?
            .set_crop_box(page, rect)?;
        self.after_edit()
    }

    /// Add an annotation on a 1-based page (item 17, D160). The old page picture is invalid after the edit.
    pub fn add_annotation(&mut self, spec: &NewPdfAnnotation) -> Result<u32, PdfError> {
        let index = self
            .doc
            .as_mut()
            .ok_or_else(|| PdfError::Damaged("no PDF is open".to_string()))?
            .add_annotation(spec)?;
        self.after_edit()?;
        Ok(index)
    }

    /// How many annotations a 1-based page has.
    pub fn annotation_count(&self, page: u32) -> usize {
        self.doc
            .as_ref()
            .map(|d| d.annotation_count(page))
            .unwrap_or(0)
    }

    /// Delete a 0-based annotation from a 1-based page (item 17, D160).
    pub fn delete_annotation(&mut self, page: u32, index: u32) -> Result<(), PdfError> {
        self.doc
            .as_mut()
            .ok_or_else(|| PdfError::Damaged("no PDF is open".to_string()))?
            .delete_annotation(page, index)?;
        self.after_edit()
    }

    /// Flatten a page's annotations into its content (item 17, D160).
    pub fn flatten_annotations(&mut self, page: u32) -> Result<(), PdfError> {
        self.doc
            .as_mut()
            .ok_or_else(|| PdfError::Damaged("no PDF is open".to_string()))?
            .flatten_annotations(page)?;
        self.after_edit()
    }

    /// Attach a file (item 17, D160).
    pub fn add_attachment(&mut self, name: &str, bytes: &[u8]) -> Result<(), PdfError> {
        self.doc
            .as_mut()
            .ok_or_else(|| PdfError::Damaged("no PDF is open".to_string()))?
            .add_attachment(name, bytes)
    }

    /// Delete a 0-based attachment (item 17, D160).
    pub fn delete_attachment(&mut self, index: u32) -> Result<(), PdfError> {
        self.doc
            .as_mut()
            .ok_or_else(|| PdfError::Damaged("no PDF is open".to_string()))?
            .delete_attachment(index)
    }

    /// The files attached to the document.
    pub fn attachments(&self) -> Vec<PdfAttachment> {
        self.doc
            .as_ref()
            .map(|d| d.attachments())
            .unwrap_or_default()
    }

    /// Copy pages from another PDF (item 17, D160).
    pub fn copy_pages_from(
        &mut self,
        other: &[u8],
        password: Option<&str>,
        pages: &[u32],
    ) -> Result<(), PdfError> {
        self.doc
            .as_mut()
            .ok_or_else(|| PdfError::Damaged("no PDF is open".to_string()))?
            .copy_pages_from(other, password, pages)?;
        self.after_edit()
    }

    /// The editable form fields and their values.
    pub fn form_field_values(&self) -> Vec<PdfFormFieldValue> {
        self.doc
            .as_ref()
            .map(|d| d.form_field_values())
            .unwrap_or_default()
    }

    /// Set a form field's value.
    pub fn set_form_field_value(&mut self, name: &str, value: &str) -> Result<(), PdfError> {
        self.doc
            .as_mut()
            .ok_or_else(|| PdfError::Damaged("no PDF is open".to_string()))?
            .set_form_field_value(name, value)?;
        // The page picture may contain the field: refresh the derived state like every other edit.
        self.after_edit()
    }

    /// A page's size in points at 100 %.
    pub fn page_size(&self, page: u32) -> Option<(f32, f32)> {
        self.sizes.get(page as usize).copied()
    }

    /// The number of pages.
    pub fn page_count(&self) -> usize {
        self.sizes.len()
    }

    /// The zoom factor: 1.0 is 100 %.
    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Sets the zoom, clamped to [`MIN_ZOOM`] and [`MAX_ZOOM`].
    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        self.clamp_scroll();
    }

    /// One zoom step in.
    pub fn zoom_in(&mut self) {
        self.set_zoom(self.zoom * ZOOM_STEP);
    }

    /// One zoom step out.
    pub fn zoom_out(&mut self) {
        self.set_zoom(self.zoom / ZOOM_STEP);
    }

    /// Fits page `page` to the viewport by width or by whole page (REQ-PDF-1 fit modes, SURF-6). The
    /// page keeps [`PAGE_MARGIN`] on every side, so the fit area is the viewport less twice the margin.
    pub fn fit(&mut self, page: usize, mode: FitMode) {
        let Some(&(w, h)) = self.sizes.get(page) else {
            return;
        };
        let (vw, vh) = self.viewport;
        if vw <= 0.0 || vh <= 0.0 {
            return;
        }
        self.set_zoom(fit_zoom(
            w,
            h,
            (vw - PAGE_MARGIN * 2.0).max(1.0),
            (vh - PAGE_MARGIN * 2.0).max(1.0),
            mode,
        ));
    }

    /// The size of the area the pages are drawn in.
    pub fn set_viewport(&mut self, width: f32, height: f32) {
        self.viewport = (width.max(0.0), height.max(0.0));
        self.clamp_scroll();
    }

    /// Scrolls by `dy` layout units, staying within the document.
    pub fn scroll_by(&mut self, dy: f32) {
        self.scroll_top += dy;
        self.clamp_scroll();
    }

    /// Where the view is, in layout units from the top of the document.
    pub fn scroll_top(&self) -> f32 {
        self.scroll_top
    }

    /// The height of each page at the current zoom.
    pub fn page_heights(&self) -> Vec<f32> {
        self.sizes.iter().map(|&(_, h)| h * self.zoom).collect()
    }

    /// The height of the whole document with its gaps.
    pub fn total_height(&self) -> f32 {
        let pages: f32 = self.page_heights().iter().sum();
        pages + PAGE_GAP * self.sizes.len().saturating_sub(1) as f32
    }

    /// The pages to draw now (REQ-PDF-1 page virtualization): the visible pages with a margin of [`OVERSCAN`].
    pub fn visible(&self) -> Range<usize> {
        if self.sizes.is_empty() {
            return 0..0;
        }
        visible_pages(
            &self.page_heights(),
            PAGE_GAP,
            self.scroll_top,
            self.viewport.1,
            OVERSCAN,
        )
    }

    /// The bitmap of page `page` at the current zoom. Pages come from the cache when they are there. A page the
    /// backend cannot render gives `None`. The dark-mode invert is not applied here, so the cache holds the page
    /// as the backend drew it; the window applies [`dark_invert`] when it draws.
    pub fn page_bitmap(&mut self, page: usize) -> Option<PageImage> {
        let raster = self.zoom * self.device_scale;
        let key = PageKey {
            page: page as u32,
            zoom_percent: (raster * 100.0).round() as u32,
        };
        if let Some(image) = self.cache.get(key) {
            return Some(image.clone());
        }
        let doc = self.doc.as_ref()?;
        let image = doc.render(page as u32, raster).ok()?;
        self.cache.put(key, image.clone());
        Some(image)
    }

    /// The outline of the document. Empty when the backend has none, which is the case for hayro (D56).
    pub fn outline_items(&self) -> Vec<regolith_markdown_pdf_core::OutlineItem> {
        self.doc.as_ref().map_or_else(Vec::new, |d| d.outline())
    }

    /// Why the text layer is not available, when the backend says so. `None` when it is available.
    pub fn text_unavailable(&self) -> Option<String> {
        let doc = self.doc.as_ref()?;
        // A 0-page PDF has no text layer rather than a damaged one (D358).
        if doc.page_count() == 0 {
            return None;
        }
        match doc.text_layer(0) {
            Err(e) => Some(e.reason()),
            Ok(_) => None,
        }
    }

    /// The distance from the top of the document to the top of page `page`, in layout units at the current zoom.
    pub fn page_top(&self, page: usize) -> f32 {
        self.sizes
            .iter()
            .take(page)
            .map(|&(_, height)| height * self.zoom + PAGE_GAP)
            .sum()
    }

    /// The text runs of page `page` (from 0), read once and kept. A page with no text, and a backend with no text
    /// layer, give none (REQ-PDF-2).
    pub fn text_runs(&mut self, page: usize) -> &[TextRun] {
        let doc = self.doc.as_ref();
        self.texts.entry(page).or_insert_with(|| {
            doc.and_then(|d| d.text_layer(page as u32).ok())
                .unwrap_or_default()
        })
    }

    /// Looks for `query` on every page, ignoring case, and keeps what it finds in page order. The first find becomes
    /// the current one. Returns how many there are. An empty query clears the search (REQ-PDF-2).
    pub fn search(&mut self, query: &str) -> usize {
        self.query = query.to_string();
        self.hits.clear();
        self.current = 0;
        if query.trim().is_empty() {
            return 0;
        }
        for page in 0..self.sizes.len() {
            let found: Vec<PdfHit> = {
                let runs = self.text_runs(page);
                find_in_text_layer(runs, query)
                    .into_iter()
                    .map(|range| PdfHit {
                        page,
                        rects: selection_rects(runs, range.clone()),
                        range,
                    })
                    .collect()
            };
            self.hits.extend(found);
        }
        self.hits.len()
    }

    /// The text of the last search.
    pub fn search_query(&self) -> &str {
        &self.query
    }

    /// Everything the last search found, in page order.
    pub fn hits(&self) -> &[PdfHit] {
        &self.hits
    }

    /// The current find, when there is one.
    pub fn current_hit(&self) -> Option<&PdfHit> {
        self.hits.get(self.current)
    }

    /// The position of the current find among all of them, from 0.
    pub fn current_hit_index(&self) -> usize {
        self.current
    }

    /// Moves to the next find (or the previous one), going round from the last to the first, and returns it.
    pub fn step_hit(&mut self, forward: bool) -> Option<&PdfHit> {
        let count = self.hits.len();
        if count == 0 {
            return None;
        }
        self.current = if forward {
            (self.current + 1) % count
        } else {
            (self.current + count - 1) % count
        };
        self.hits.get(self.current)
    }

    /// Scrolls so the current find is a little below the top of the view.
    pub fn scroll_to_current_hit(&mut self) {
        let Some(hit) = self.hits.get(self.current) else {
            return;
        };
        let inside = hit.rects.first().map_or(0.0, |rect| rect.y) * self.zoom;
        let target = self.page_top(hit.page) + inside - self.viewport.1 * 0.3;
        self.scroll_by(target - self.scroll_top);
    }

    /// Forgets the search.
    pub fn clear_search(&mut self) {
        self.query.clear();
        self.hits.clear();
        self.current = 0;
    }

    /// Starts a selection at a point of page `page`, in points from the top left of the page (REQ-PDF-2). A page with
    /// no text has no selection.
    pub fn begin_selection(&mut self, page: usize, x: f32, y: f32) {
        let caret = caret_at_point(self.text_runs(page), x, y);
        self.selection = caret.map(|caret| PdfSelection {
            page,
            anchor: caret,
            caret,
        });
    }

    /// Drags the selection to a point of the same page. A point on another page is ignored.
    pub fn extend_selection(&mut self, page: usize, x: f32, y: f32) {
        let Some(selection) = self.selection else {
            return;
        };
        if page != selection.page {
            return;
        }
        if let Some(caret) = caret_at_point(self.text_runs(page), x, y) {
            self.selection = Some(PdfSelection { caret, ..selection });
        }
    }

    /// Whether some text is selected.
    pub fn has_selection(&self) -> bool {
        self.selection.is_some_and(|s| s.anchor != s.caret)
    }

    /// Drops the selection.
    pub fn clear_selection(&mut self) {
        self.selection = None;
    }

    fn selected_range(&self) -> Option<(usize, Range<usize>)> {
        let selection = self.selection?;
        Some((
            selection.page,
            selection.anchor.min(selection.caret)..selection.anchor.max(selection.caret),
        ))
    }

    /// The rectangles of the selection on page `page`, in points from the top left of the page.
    pub fn selection_rects_on(&mut self, page: usize) -> Vec<RectF> {
        match self.selected_range() {
            Some((selected_page, range)) if selected_page == page => {
                selection_rects(self.text_runs(page), range)
            }
            _ => Vec::new(),
        }
    }

    /// The selected text, as it is copied. `None` when nothing is selected.
    pub fn selected_text(&mut self) -> Option<String> {
        let (page, range) = self.selected_range()?;
        let text = text_of_range(self.text_runs(page), range);
        (!text.is_empty()).then_some(text)
    }

    /// The current selection as an annotation's raw parts: the 1-based page, the rectangles in points
    /// and the text. `None` when nothing (or nothing readable) is selected. Used for highlights (REQ-PDF-2).
    pub fn selected_for_annotation(&mut self) -> Option<(u32, Vec<RectF>, String)> {
        let (page, range) = self.selected_range()?;
        let runs = self.text_runs(page);
        let rects = selection_rects(runs, range.clone());
        let text = text_of_range(runs, range);
        (!rects.is_empty() && !text.is_empty()).then_some((page as u32 + 1, rects, text))
    }

    /// The link under a point of page `page`, in points from the top left of the page (REQ-PDF-2).
    pub fn link_at(&mut self, page: usize, x: f32, y: f32) -> Option<PageLink> {
        let doc = self.doc.as_ref()?;
        let links = self
            .links
            .entry(page)
            .or_insert_with(|| doc.links(page as u32));
        link_at_point(links, x, y).cloned()
    }

    fn clamp_scroll(&mut self) {
        let max = (self.total_height() - self.viewport.1).max(0.0);
        self.scroll_top = self.scroll_top.clamp(0.0, max);
    }
}

/// The dark-mode invert (REQ-PDF-1): each colour channel is inverted and the alpha channel is kept, so a page
/// reads light on dark without its transparency changing. A trailing partial pixel is dropped.
pub fn dark_invert(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len() - rgba.len() % 4);
    for px in rgba.as_chunks::<4>().0 {
        out.extend_from_slice(&[255 - px[0], 255 - px[1], 255 - px[2], px[3]]);
    }
    out
}
