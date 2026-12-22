//! Editor inline images (slice 8, D353): a note's `![](src)` pictures — standalone
//! lines and mid-text images alike — draw in the editor instead of showing their raw
//! source, wired through the engine seam that existed since W4.
//!
//! The seam (`EditorState::set_block_image_provider`, editor-engine `lib.rs:1722`):
//! the provider is handed the written `src` and returns a cached
//! `Arc<RenderImage>`, or `None` while the picture is still coming (the line shows
//! its raw source, and the caret line always does — that rule is the engine's). One
//! provider serves both call sites: standalone lines fit to the column width at
//! natural size (`block_img`, honouring an engine-side `{width=N}`) and mid-text
//! images at ~40 px tall (`shape_inline_images`). Following the canvas-embed
//! precedent (`window/embed.rs`, C5a), the closure cannot resolve or decode anything
//! — it runs during the editor's own layout, outside any `RootView` borrow — so it
//! records a request for the next tick (`tick_editor_images`, beside
//! `tick_canvas_embeds` on the block tick) and answers the cached picture once the
//! background job has landed.
//!
//! Resolution and decode live in the tick and off the UI thread: the written `src`
//! resolves like an embed target (the asking note's own resolver from its base
//! file, else the exact vault path, else the unique vault-wide name), the bytes go
//! through the media thumbnail cache at a 1024 px bucket (stored once per content
//! hash, shared with the file tree's cache tree — standalone fit-to-width needs more
//! than the tree's small bucket), the cached PNG decodes back to a raster, and the
//! picture is built the `page_picture` way (`window/pdf.rs`: RGBA in, red/blue
//! swapped for GPUI's BGRA). Pictures cache by resolved path + file fingerprint, so
//! an edited image replaces its drawing at the next request after the watcher moves
//! the stamp. Each resolved picture logs `image ready <path>` once; a failure logs
//! `image failed <path>: <reason>` once and leaves the raw source standing — an
//! image is ambient chrome, never an error surface (the thumbnail rule).
//!
//! Recorded non-goals for this slice (D353): markdown size-in-alt
//! (`![alt|300x200](src)`) never reaches the host — the engine passes only `src`
//! (`element.rs:2910`), so honouring it needs an engine change, and the standalone
//! `{width=N}` form the engine already handles keeps working. A standalone wiki embed
//! (`![[image.png|320]]`) comes through the same seam (D360). Remote (`http…`,
//! `data:`) and undecodable sources (PDF, SVG, GIF…) are never requested at all —
//! the media dispatch decodes PNG/JPEG/JXL/WebP only, and a PDF's inline paint is
//! the unset chip provider's business, unchanged.

use std::path::Path;

use regolith_markdown_media::{Raster, ThumbnailCache, decode_png};

use super::embed::EmbedHost;
use super::thumbnail::fingerprint_of;
use super::*;

/// The long edge of the cached raster an editor picture is decoded at: the file
/// tree's bucket is sized for a row, while a standalone image line paints at
/// column width, so editor pictures keep their own, larger bucket in the same
/// content-hash cache tree.
pub(super) const EDITOR_IMAGE_MAX_SIDE: u32 = 1024;

/// The provider cache key: the asking editor's entity id (so the same written
/// `src` in two notes resolving to different files never shares a picture) and
/// the `src` as written.
pub(super) type EditorImageProviderKey = (u64, String);

/// The decoded cache key: the resolved vault path and the fingerprint of the file
/// it was decoded from, so an edit on disk misses and re-decodes.
pub(super) type EditorImageCanonicalKey = (String, crate::thumbnail::ThumbFingerprint);

/// One provider request, from an editor's layout to the next tick: the cache key,
/// the asking editor, its host kind (for waking and for the resolution base) and
/// the `src` as written.
#[derive(Clone, Debug)]
pub(super) struct EditorImageRequest {
    /// The provider cache key: `(asking editor's entity id, written src)`.
    pub(super) key: EditorImageProviderKey,
    /// The asking editor's entity id: how the tick finds the asking tab (a tab
    /// editor serves whichever note its tab shows, and resolution bases on it).
    pub(super) install_id: u64,
    /// Which kind of editor asked.
    pub(super) host: EmbedHost,
    /// The `src` as written (`attachments/hello.png`).
    pub(super) src: String,
}

/// The cleaned written `src`: trimmed, a markdown title after the path dropped,
/// `<…>` unwrapped, any `#fragment` or `?query` dropped, and `%XX` escapes
/// decoded (markdown writes spaced file names percent-encoded). Pure.
fn clean_editor_image_src(src: &str) -> String {
    let trimmed = src.trim();
    // D358: unwrap `<...>` before splitting on whitespace, so a spaced angle-bracket
    // destination (`<attachments/my photo.png> "title"`) survives whole.
    let target = if let Some(rest) = trimmed.strip_prefix('<') {
        match rest.find('>') {
            Some(end) => &rest[..end],
            None => rest,
        }
    } else {
        // The engine hands over the destination alone, so a space belongs to the name (D360);
        // only a quoted title may follow it.
        let title = trimmed
            .match_indices([' ', '\t'])
            .map(|(at, _)| at)
            .find(|at| trimmed[at + 1..].starts_with(['"', '\'']));
        trimmed[..title.unwrap_or(trimmed.len())].trim_end()
    };
    let path = target.split(['#', '?']).next().unwrap_or_default();
    percent_decode(path)
}

/// Decode `%XX` escapes to bytes, lossily: a malformed escape stays literal.
pub(super) fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            )
        {
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether a vault path's extension is a raster the media dispatch decodes
/// (PNG, JPEG, JPEG XL, WebP) — the editor-picture formats. Case-insensitive,
/// the tree's own extension test. Pure.
fn editor_image_extension(path: &str) -> bool {
    let Some((_, ext)) = path.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "jxl" | "webp"
    )
}

/// Whether a written `src` is worth a request at all: a non-empty local path to
/// a decodable raster. Remote (`http://…`, protocol-relative, `data:`) and every
/// undecodable extension are refused synchronously — the provider answers `None`
/// and no request, job or log line is ever made for them. Pure.
fn editor_image_eligible(src: &str) -> bool {
    let target = clean_editor_image_src(src);
    !target.is_empty()
        && !target.contains("://")
        && !target.starts_with("//")
        && !target
            .get(..5)
            .is_some_and(|head| head.eq_ignore_ascii_case("data:"))
        && editor_image_extension(&target)
}

/// The one vault image a written target names without a base file: an exact
/// (case-insensitive) vault path first, else the unique vault-wide name match
/// ([`vault_wide_name_match`], the `find_canvas_file` precedent). `None` when
/// nothing — or, for a bare name, more than one file — matches, and always
/// `None` for a non-raster extension. Pure over the window's file list.
pub(super) fn find_editor_image_file(files: &[VaultPath], target: &str) -> Option<VaultPath> {
    let wanted = target.trim().trim_start_matches('/');
    if editor_image_extension(wanted)
        && let Some(path) = files
            .iter()
            .find(|file| file.as_str().eq_ignore_ascii_case(wanted))
    {
        return Some(path.clone());
    }
    vault_wide_name_match(files, target).filter(|path| editor_image_extension(path.as_str()))
}

/// Make one editor picture on a background thread: read the source, let the
/// media cache decode-and-store it at the editor bucket, then decode the cached
/// PNG back to a raster. The disk entry lands even if every asking editor has
/// moved on by the time the job finishes; the landing apply decides what is
/// still wanted.
fn produce_editor_image(cache: &ThumbnailCache, disk: &Path) -> Result<Raster, String> {
    let bytes =
        read_regular(disk, MAX_ATTACHMENT_BYTES).map_err(|e| format!("{}: {e}", disk.display()))?;
    let path = cache
        .get_or_create(&bytes, EDITOR_IMAGE_MAX_SIDE)
        .map_err(|e| format!("{e:?}"))?;
    let png = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    decode_png(&png).map_err(|e| format!("{e:?}"))
}

/// Turns a decoded raster into the picture the engine paints, the
/// `page_picture` shape (`window/pdf.rs`): the raster is RGBA and GPUI draws
/// BGRA, so red and blue swap. No dark inversion — editor pictures show the
/// file as written, theme-neutral like a cached thumbnail.
pub(super) fn render_image_from_raster(raster: &Raster) -> Option<Arc<RenderImage>> {
    let mut pixels = raster.rgba.clone();
    for px in pixels.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
    let buffer = image::RgbaImage::from_raw(raster.width, raster.height, pixels)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

impl RootView {
    /// Install the inline-image provider on one editor (D353): the closure
    /// classifies synchronously from the written `src` (remote and undecodable
    /// sources answer `None` at once), answers the cached picture, or records
    /// the request for the next tick. It captures only shared maps and the
    /// editor's entity id: never the editor itself (a strong capture would
    /// cycle) and never `self` (the provider runs during the editor's own
    /// layout, outside any `RootView` borrow; the tick, which owns the session
    /// and the file list, does the resolving).
    pub(super) fn install_editor_image_provider(
        &self,
        editor: &Entity<EditorState>,
        host: EmbedHost,
        cx: &mut Context<Self>,
    ) {
        let install_id = editor.entity_id().as_u64();
        let (pending, cache, requested) = (
            self.editor_image_pending.clone(),
            self.editor_image_cache.clone(),
            self.editor_image_requested.clone(),
        );
        editor.update(cx, |ed, _| {
            ed.set_block_image_provider(move |src: &str| {
                if !editor_image_eligible(src) {
                    return None;
                }
                let key: EditorImageProviderKey = (install_id, src.to_string());
                if let Some(img) = cache.borrow().get(&key) {
                    return Some(img.clone());
                }
                if requested.borrow_mut().insert(key.clone()) {
                    pending.borrow_mut().push(EditorImageRequest {
                        key,
                        install_id,
                        host: host.clone(),
                        src: src.to_string(),
                    });
                }
                None
            });
        });
    }

    /// The resolution base of one request (the `resolve_embed_content` rule):
    /// the asking tab's own note for a tab editor (found by the entity id the
    /// provider recorded), else the board the card or face sits on. `None` (a
    /// loose or empty tab) falls through to the vault-wide name match.
    fn editor_image_base(&self, request: &EditorImageRequest) -> Option<VaultPath> {
        match &request.host {
            EmbedHost::Tab => self
                .all_tabs()
                .find(|tab| tab.editor.entity_id().as_u64() == request.install_id)
                .and_then(|tab| tab.open.as_ref())
                .map(|open| open.path.clone()),
            EmbedHost::CardEditor | EmbedHost::Face(_) => {
                self.canvas.as_ref().and_then(|state| state.path.clone())
            }
        }
    }

    /// Resolve one request's written `src` to the vault image it names: the
    /// asking note's own resolver when the host has a base file, else the exact
    /// vault path, else the unique vault-wide name. `None` means unresolved —
    /// the line keeps its raw source.
    fn resolve_editor_image(&self, request: &EditorImageRequest) -> Option<VaultPath> {
        let target = clean_editor_image_src(&request.src);
        self.editor_image_base(request)
            .and_then(|from| self.with_session(|s| s.resolve_link(&from, &target)))
            .and_then(|resolution| match resolution {
                Resolution::Resolved(path) if editor_image_extension(path.as_str()) => Some(path),
                _ => None,
            })
            .or_else(|| find_editor_image_file(&self.files, &target))
    }

    /// Wake each asking host once, for the editors waiting on one landed or
    /// failed picture batch (the `notify_embed_hosts` discipline).
    fn notify_editor_image_hosts(&self, hosts: &[EmbedHost], cx: &mut Context<Self>) {
        self.notify_embed_hosts(hosts, cx);
    }

    /// Apply one background job's landing (D353): file the picture (or the
    /// failure) under every waiting provider key, log the outcome once for the
    /// resolved path, and wake the asking editors so their next layout reads
    /// the cache. A job whose waiters a stamp clear dropped still files its
    /// canonical entry — the next request for that fingerprint hits it.
    fn editor_image_landed(
        &mut self,
        canonical: EditorImageCanonicalKey,
        outcome: Result<Raster, String>,
        cx: &mut Context<Self>,
    ) {
        self.editor_image_inflight.remove(&canonical);
        let waiting = self
            .editor_image_waiting
            .remove(&canonical)
            .unwrap_or_default();
        let mut hosts: Vec<EmbedHost> = Vec::new();
        for (_, host) in &waiting {
            if !hosts.contains(host) {
                hosts.push(host.clone());
            }
        }
        let path = canonical.0.clone();
        match outcome {
            Ok(raster) => match render_image_from_raster(&raster) {
                Some(img) => {
                    self.editor_image_ready.insert(canonical, img.clone());
                    for (key, _) in &waiting {
                        self.editor_image_cache
                            .borrow_mut()
                            .insert(key.clone(), img.clone());
                    }
                    self.log.event("image", &format!("ready {path}"));
                }
                None => {
                    self.log.event(
                        "image",
                        &format!("failed {path}: the decoded image is damaged"),
                    );
                }
            },
            Err(reason) => {
                self.log.event("image", &format!("failed {path}: {reason}"));
            }
        }
        self.notify_editor_image_hosts(&hosts, cx);
        cx.notify();
    }

    /// Serve the image requests the editors' providers recorded (D353): resolve
    /// each at the current stamps, answer from the decoded cache when it holds
    /// the file's current fingerprint, join an in-flight decode when one is
    /// running, or start the one background decode for that file. Runs on the
    /// block tick's 50 ms loop beside `tick_canvas_embeds`. A stamp change (the
    /// file list or the session index moved) drops the provider cache, the
    /// request marks and the decoded cache — the providers re-ask on their next
    /// layout and the tick rebuilds — while jobs already running still land
    /// under their fingerprint keys.
    pub(super) fn tick_editor_images(&mut self, cx: &mut Context<Self>) {
        let stamp = (
            self.files_version,
            self.with_session(|s| s.index().version()).unwrap_or(0),
        );
        if self.editor_image_stamp != Some(stamp) {
            if self.editor_image_stamp.is_some() {
                self.editor_image_cache.borrow_mut().clear();
                self.editor_image_requested.borrow_mut().clear();
                self.editor_image_ready.clear();
                cx.notify();
            }
            self.editor_image_stamp = Some(stamp);
        }
        let pending = std::mem::take(&mut *self.editor_image_pending.borrow_mut());
        if pending.is_empty() {
            return;
        }
        // Group by resolved file + fingerprint, in first-asked order, so one
        // decode serves every editor that asked for the same picture.
        let mut groups: Vec<(
            EditorImageCanonicalKey,
            Vec<(EditorImageProviderKey, EmbedHost)>,
        )> = Vec::new();
        for request in pending {
            let Some(path) = self.resolve_editor_image(&request) else {
                let target = clean_editor_image_src(&request.src);
                self.log.event(
                    "image",
                    &format!("failed {target}: no such image in this vault"),
                );
                continue;
            };
            let disk = self.vault_root.join(path.as_str());
            let Some(fingerprint) = fingerprint_of(&disk) else {
                self.log.event(
                    "image",
                    &format!("failed {}: could not be read", path.as_str()),
                );
                continue;
            };
            let canonical = (path.as_str().to_string(), fingerprint);
            let Some((_, waiters)) = groups.iter_mut().find(|(key, _)| *key == canonical) else {
                groups.push((canonical, Vec::new()));
                let (_, waiters) = groups.last_mut().expect("just pushed");
                waiters.push((request.key, request.host));
                continue;
            };
            waiters.push((request.key, request.host));
        }
        let mut woken: Vec<EmbedHost> = Vec::new();
        for (canonical, waiters) in groups {
            if let Some(img) = self.editor_image_ready.get(&canonical) {
                let img = img.clone();
                for (key, host) in &waiters {
                    self.editor_image_cache
                        .borrow_mut()
                        .insert(key.clone(), img.clone());
                    if !woken.contains(host) {
                        woken.push(host.clone());
                    }
                }
                self.log.event("image", &format!("ready {}", canonical.0));
                continue;
            }
            if self.editor_image_inflight.contains(&canonical) {
                self.editor_image_waiting
                    .entry(canonical)
                    .or_default()
                    .extend(waiters);
                continue;
            }
            // Start the one decode this fingerprint is allowed, on the
            // background executor, the `want_thumbnail` shape: the job body is
            // wrapped so a decoder panic degrades to this slice's one failure
            // line instead of unwinding into the executor.
            self.editor_image_inflight.insert(canonical.clone());
            self.editor_image_waiting.insert(canonical.clone(), waiters);
            let disk = self.vault_root.join(&canonical.0);
            let cache = ThumbnailCache::new(&crate::applog::vault_cache_dir(&self.vault_root));
            let task = cx.background_executor().spawn(async move {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    produce_editor_image(&cache, &disk)
                }))
                .map_err(|_| "the image job panicked".to_string())
                .and_then(|outcome| outcome)
            });
            cx.spawn(async move |this, cx| {
                let outcome = task.await;
                this.update(cx, |this, cx| {
                    this.editor_image_landed(canonical, outcome, cx);
                })
                .ok();
            })
            .detach();
        }
        if !woken.is_empty() {
            self.notify_editor_image_hosts(&woken, cx);
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// D353 (req_img_7): only a local raster path is ever requested — a remote,
    /// data or undecodable source answers `None` in the closure and queues
    /// nothing, job or log line.
    #[test]
    fn req_img_7_1_only_a_local_raster_src_is_requested() {
        assert!(editor_image_eligible("attachments/hello.png"));
        assert!(editor_image_eligible("PHOTO.JPEG"));
        assert!(editor_image_eligible("a/b.webp"));
        assert!(editor_image_eligible("scan.jxl"));
        assert!(!editor_image_eligible("https://example.com/a.png"));
        assert!(!editor_image_eligible("//example.com/a.png"));
        assert!(!editor_image_eligible("data:image/png;base64,iVBOR"));
        assert!(!editor_image_eligible("doc.pdf"));
        assert!(!editor_image_eligible("icon.svg"));
        assert!(!editor_image_eligible("anim.gif"));
        assert!(!editor_image_eligible(""));
        assert!(!editor_image_eligible("no-extension"));
    }

    /// D353 (req_img_7): the written `src` cleaned for resolution — title
    /// dropped, angle brackets unwrapped, fragment/query cut, percent escapes
    /// decoded.
    #[test]
    fn req_img_7_2_the_written_src_is_cleaned_for_resolution() {
        assert_eq!(
            clean_editor_image_src("attachments/hello.png"),
            "attachments/hello.png"
        );
        assert_eq!(
            clean_editor_image_src("  attachments/hello.png \"a title\""),
            "attachments/hello.png"
        );
        assert_eq!(
            clean_editor_image_src("<attachments/hello.png>"),
            "attachments/hello.png"
        );
        assert_eq!(
            clean_editor_image_src("<attachments/my photo.png>"),
            "attachments/my photo.png"
        );
        assert_eq!(
            clean_editor_image_src("<attachments/my photo.png> \"a title\""),
            "attachments/my photo.png"
        );
        assert_eq!(
            clean_editor_image_src("attachments/my photo (1).png"),
            "attachments/my photo (1).png"
        );
        assert_eq!(
            clean_editor_image_src("attachments/hello.png#page=2"),
            "attachments/hello.png"
        );
        assert_eq!(
            clean_editor_image_src("attachments/my%20photo.png"),
            "attachments/my photo.png"
        );
        assert_eq!(
            clean_editor_image_src("%zz"),
            "%zz",
            "a bad escape stays literal"
        );
    }

    /// D353 (req_img_7): vault resolution without a base file — an exact path
    /// first, then the unique vault-wide name; an ambiguous bare name and a
    /// non-raster file are unresolved, never guessed.
    #[test]
    fn req_img_7_3_a_written_src_resolves_exactly_or_uniquely() {
        let files = vec![
            VaultPath::new("attachments/hello.png").unwrap(),
            VaultPath::new("notes/hello.png").unwrap(),
            VaultPath::new("attachments/diagram.pdf").unwrap(),
            VaultPath::new("Welcome.md").unwrap(),
        ];
        assert_eq!(
            find_editor_image_file(&files, "attachments/hello.png")
                .as_ref()
                .map(|p| p.as_str()),
            Some("attachments/hello.png"),
            "an exact vault path wins over the ambiguous bare name"
        );
        assert_eq!(
            find_editor_image_file(&files, "hello.png"),
            None,
            "two files with one name are ambiguous, not guessed"
        );
        assert_eq!(
            find_editor_image_file(&files, "diagram.pdf"),
            None,
            "a PDF is not an editor picture"
        );
        assert_eq!(
            find_editor_image_file(&files, "Missing.png"),
            None,
            "no match is unresolved"
        );
        assert_eq!(
            find_editor_image_file(&files, "Welcome.md"),
            None,
            "a note is not an editor picture"
        );
    }

    /// D353 (req_img_7): the picture is built the `page_picture` way — raster
    /// bytes swap red and blue for GPUI's BGRA order, size preserved.
    #[test]
    fn req_img_7_4_the_picture_swaps_red_and_blue_like_a_pdf_page() {
        let raster = Raster {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 255, 0, 0, 255, 128],
        };
        let img = render_image_from_raster(&raster).expect("the raster builds a picture");
        assert_eq!(img.size(0).width.0, 2);
        assert_eq!(img.size(0).height.0, 1);
        assert_eq!(
            img.as_bytes(0),
            Some(&[0, 0, 255, 255, 255, 0, 0, 128][..]),
            "red and blue trade places, alpha untouched"
        );
    }
}
