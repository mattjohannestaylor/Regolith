//! The file tree's thumbnails, window side (REQ-IMG-5): owns the vault's [`ThumbnailCache`] and
//! the headless request model (`crate::thumbnail`), runs each made-once decode off the UI thread
//! on the background executor, and applies the outcome when it lands — the `run_ocr` shape in
//! `window/media.rs`. A row whose picture is not ready (or failed) draws exactly as it did before
//! thumbnails existed: the request is ambient chrome, never an error surface.

use std::path::Path;

use regolith_markdown_media::{ThumbnailCache, content_hash};

use super::*;

/// What one background thumbnail job came back with.
enum ThumbnailJob {
    /// The cached thumbnail's PNG bytes.
    Ready(Vec<u8>),
    /// Why it failed, for the one log line.
    Failed(String),
}

/// The thumbnails of one vault: its cache on disk and the in-memory request state. Rebuilt when
/// a vault opens (running the cache cap prune once, at construction) and emptied when it closes.
pub(super) struct ThumbnailManager {
    root: PathBuf,
    cache: ThumbnailCache,
    model: crate::thumbnail::ThumbnailModel,
}

impl ThumbnailManager {
    /// No vault: an empty root whose cache is never reached (`tree_thumbnail` checks the root).
    pub(super) fn empty() -> ThumbnailManager {
        ThumbnailManager {
            root: PathBuf::new(),
            cache: ThumbnailCache::new(Path::new("")),
            model: crate::thumbnail::ThumbnailModel::new(),
        }
    }

    /// A vault's manager: construct its cache and prune the cache tree to the saved cap, once —
    /// never per thumbnail (the extract cache's construction-time placement).
    fn open(root: PathBuf) -> ThumbnailManager {
        if root.as_os_str().is_empty() {
            return ThumbnailManager::empty();
        }
        let cache = ThumbnailCache::new(&crate::applog::vault_cache_dir(&root));
        {
            cache.prune_to_cap(crate::themepref::thumbnails_cache_max_bytes());
        }
        ThumbnailManager {
            root,
            cache,
            model: crate::thumbnail::ThumbnailModel::new(),
        }
    }
}

/// Whether a tree row can have a picture: the raster formats the media dispatch decodes, plus PDF
/// (first page). Everything else keeps today's row with no request made.
fn thumbnail_eligible(path: &str) -> bool {
    let Some((_, ext)) = path.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "jxl" | "webp" | "pdf"
    )
}

/// The fingerprint of the file at `disk`, for the request key: its length and modification time.
pub(super) fn fingerprint_of(disk: &Path) -> Option<crate::thumbnail::ThumbFingerprint> {
    let meta = std::fs::metadata(disk).ok()?;
    let modified_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
    Some(crate::thumbnail::ThumbFingerprint {
        len: meta.len(),
        modified_ns,
    })
}

/// Make one thumbnail on a background thread and return its PNG bytes: read the source, then let
/// the media cache decode-and-store it (raster images) or render the PDF's first page into a
/// raster and store that. The disk entry lands even if the window has stopped caring by the time
/// the job finishes; the model decides whether the picture is still wanted.
fn produce_thumbnail(
    cache: &ThumbnailCache,
    disk: &Path,
    is_pdf: bool,
    max_side: u32,
) -> Result<Vec<u8>, String> {
    let bytes =
        read_regular(disk, MAX_ATTACHMENT_BYTES).map_err(|e| format!("{}: {e}", disk.display()))?;
    let path = if is_pdf {
        let raster = pdf_first_page_raster(&bytes, max_side)?;
        cache
            .get_or_create_raster(&content_hash(&bytes), &raster, max_side)
            .map_err(|e| format!("{e:?}"))?
    } else {
        cache
            .get_or_create(&bytes, max_side)
            .map_err(|e| format!("{e:?}"))?
    };
    std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
}

/// A PDF's first page as a raster, rendered at a zoom computed from the page's own size so its
/// long edge lands at `max_side` — never a full-page bitmap shrunk afterwards. Colour, as
/// rendered: no dark inversion (that is the PDF pane's display choice; a cached thumbnail stays
/// theme-neutral) and no fallback when the PDF library is missing (D159) — every failure here is
/// a silent placeholder upstream, password-protected documents included, never a prompt.
fn pdf_first_page_raster(bytes: &[u8], max_side: u32) -> Result<Raster, String> {
    let engine = super::pdf::pdf_engine();
    let Some(backend) = engine.backend.as_deref() else {
        return Err("the PDF library is not available".to_string());
    };
    // One document per thumbnail: a `PdfDocument` is only `Send`, not `Sync`.
    let doc = backend.open(bytes, None).map_err(|e| format!("{e:?}"))?;
    let (width, height) = doc
        .page_size(0)
        .ok_or_else(|| "the PDF has no first page".to_string())?;
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return Err("the PDF's first page has no size".to_string());
    }
    let zoom = max_side as f32 / width.max(height);
    let page = doc.render(0, zoom).map_err(|e| format!("{e:?}"))?;
    Raster::new(page.width, page.height, page.rgba)
        .ok_or_else(|| "the rendered first page is damaged".to_string())
}

impl RootView {
    /// A vault opened in this window: build its thumbnail cache (pruning it to the cap once) and
    /// start with fresh request state.
    pub(super) fn thumbnail_vault_opened(&mut self) {
        self.thumbnails = ThumbnailManager::open(self.vault_root.clone());
    }

    /// No vault any more: drop the cache handle and every remembered picture.
    pub(super) fn thumbnail_vault_closed(&mut self) {
        self.thumbnails = ThumbnailManager::empty();
    }

    /// A watcher batch says this path changed on disk: forget its picture, its failure and its
    /// in-flight mark, so the next draw asks again at the new fingerprint.
    pub(super) fn invalidate_thumbnails(&mut self, path: &str) {
        self.thumbnails.model.invalidate(path);
    }

    /// The ready picture for a tree row's file, asking for one when there is none yet. The
    /// picture bytes come from the in-memory ready map (the job read them back from the cache
    /// file); rendering never re-reads or re-hashes the source. `None` is today's placeholder row.
    pub(super) fn tree_thumbnail(
        &mut self,
        path: &str,
        cx: &mut Context<Self>,
    ) -> Option<Arc<Vec<u8>>> {
        if self.thumbnails.root.as_os_str().is_empty() || !thumbnail_eligible(path) {
            return None;
        }
        let max_side = crate::thumbnail::thumbnail_bucket(self.metrics.ui_scale);
        if let Some(bytes) = self.thumbnails.model.ready_for(path, max_side) {
            return Some(bytes);
        }
        self.want_thumbnail(path, max_side, cx);
        None
    }

    /// Start the one decode this key is allowed, on the background executor, when the model says
    /// to. The job body is wrapped in `catch_unwind` so a decoder panic degrades to a placeholder
    /// instead of unwinding into the executor; every outcome is logged once, here at the apply.
    fn want_thumbnail(&mut self, path: &str, max_side: u32, cx: &mut Context<Self>) {
        let disk = self.vault_root.join(path);
        let Some(fingerprint) = fingerprint_of(&disk) else {
            return;
        };
        let key = crate::thumbnail::ThumbnailKey {
            path: path.to_string(),
            max_side,
            fingerprint,
        };
        if !matches!(
            self.thumbnails.model.want(&key),
            crate::thumbnail::WantOutcome::Start
        ) {
            return;
        }
        let is_pdf = path
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("pdf"));
        let cache = self.thumbnails.cache.clone();
        let task = cx.background_executor().spawn(async move {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                produce_thumbnail(&cache, &disk, is_pdf, max_side)
            }));
            match outcome {
                Ok(Ok(bytes)) => ThumbnailJob::Ready(bytes),
                Ok(Err(reason)) => ThumbnailJob::Failed(reason),
                Err(_) => ThumbnailJob::Failed("the thumbnail job panicked".to_string()),
            }
        });
        cx.spawn(async move |this, cx| {
            let outcome = task.await;
            this.update(cx, |this, cx| {
                match outcome {
                    ThumbnailJob::Ready(bytes) => {
                        this.thumbnails.model.complete_ready(&key, Arc::new(bytes));
                        this.log.event("thumbnail", &format!("ready {}", key.path));
                    }
                    ThumbnailJob::Failed(reason) => {
                        this.thumbnails.model.complete_failed(&key);
                        this.log
                            .event("thumbnail", &format!("failed {}: {reason}", key.path));
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}
