//! The PDF viewer's state, headless (REQ-PDF-1, REQ-PDF-2). It talks only to the `pdf-core` traits: a
//! [`PdfBackend`] opens the bytes, and the [`PdfDocument`] it returns renders pages and answers outline, text and
//! link questions. Nothing here names a renderer, so the backend can change without touching the viewer (D7, D56).
//! The window draws what [`PdfView`] says: which pages are visible, at what zoom, and what the failure was.

use std::ops::Range;

use regolith_markdown_pdf_core::{
    FitMode, PageCache, PageImage, PageKey, PdfBackend, PdfDocument, PdfError, fit_zoom,
    new_page_cache, visible_pages,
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

/// Why a file is not open (REQ-PDF-1). A password prompt is not a failure that offers the system viewer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PdfFailure {
    /// The file is encrypted and needs a password.
    PasswordRequired,
    /// The password given is wrong.
    WrongPassword,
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
pub struct PdfView {
    doc: Option<Box<dyn PdfDocument>>,
    /// Page sizes in points, at 100 %.
    sizes: Vec<(f32, f32)>,
    zoom: f32,
    scroll_top: f32,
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
            sizes: Vec::new(),
            zoom: 1.0,
            scroll_top: 0.0,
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

    /// Fits page `page` to the viewport by width or by whole page (REQ-PDF-1 fit modes).
    pub fn fit(&mut self, page: usize, mode: FitMode) {
        let Some(&(w, h)) = self.sizes.get(page) else {
            return;
        };
        let (vw, vh) = self.viewport;
        if vw <= 0.0 || vh <= 0.0 {
            return;
        }
        self.set_zoom(fit_zoom(w, h, vw, vh, mode));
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
        match doc.text_layer(0) {
            Err(e) => Some(e.reason()),
            Ok(_) => None,
        }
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
    for px in rgba.chunks_exact(4) {
        out.extend_from_slice(&[255 - px[0], 255 - px[1], 255 - px[2], px[3]]);
    }
    out
}
