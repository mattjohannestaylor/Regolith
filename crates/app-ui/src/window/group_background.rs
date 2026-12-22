//! A canvas group's background picture, window side (C6 groups, slice 1b): the D331 thumbnail
//! discipline for one more surface, behind a group rectangle instead of a tree row.
//!
//! The loading reuses the tree thumbnails' two public pieces rather than a new decode path:
//! the headless request model (`crate::thumbnail::ThumbnailModel` — fingerprint-keyed, in-flight
//! cap, negative cache, ready cap) and `media`'s public thumbnail store
//! (`ThumbnailCache::get_or_create`, which decodes PNG/JPEG/JPEG XL/WebP from bytes and stores a
//! PNG). The one decode entry that store needs is public, so no `media` API had to widen. What
//! is separate here is the manager instance: its own model, so a 1024 px background picture
//! neither evicts nor queues behind the tree's 48 px row pictures (and the reverse), while the
//! disk cache is the same content-addressed tree the tree manager prunes at vault open — a
//! background made once is the same file a tree row at that size would read. Decoding runs on
//! the background executor behind `catch_unwind`, exactly as `window/thumbnail.rs` does; the
//! pane only ever draws from the model's ready map, never reads a file, and a picture that is
//! missing, undecodable or still decoding draws the group's plain fill.

use std::path::Path;

use regolith_markdown_media::ThumbnailCache;

use super::*;

/// What one background picture job came back with.
enum GroupBackgroundJob {
    /// The cached picture's PNG bytes.
    Ready(Vec<u8>),
    /// Why it failed, for the one log line.
    Failed(String),
}

/// The group background pictures of one vault: the shared thumbnail disk cache and this
/// surface's own request state. Rebuilt when a vault opens and emptied when it closes, beside
/// the tree thumbnails' manager (`window/thumbnail.rs`); its cache needs no prune of its own —
/// it names the same files that manager prunes to the saved cap at construction.
pub(super) struct GroupBackgroundManager {
    root: PathBuf,
    cache: ThumbnailCache,
    model: crate::thumbnail::ThumbnailModel,
}

impl GroupBackgroundManager {
    /// No vault: an empty root whose cache is never reached (`group_background_picture`
    /// checks the root).
    pub(super) fn empty() -> GroupBackgroundManager {
        GroupBackgroundManager {
            root: PathBuf::new(),
            cache: ThumbnailCache::new(Path::new("")),
            model: crate::thumbnail::ThumbnailModel::new(),
        }
    }

    /// A vault's manager: the vault's thumbnail cache (no prune — see the struct doc) and
    /// fresh request state.
    fn open(root: PathBuf) -> GroupBackgroundManager {
        GroupBackgroundManager {
            cache: ThumbnailCache::new(&crate::applog::vault_cache_dir(&root)),
            root,
            model: crate::thumbnail::ThumbnailModel::new(),
        }
    }
}

/// The fingerprint of the file at `disk`, for the request key: its length and modification
/// time (the tree thumbnail manager's `fingerprint_of`, `window/thumbnail.rs`).
fn fingerprint_of(disk: &Path) -> Option<crate::thumbnail::ThumbFingerprint> {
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

/// Make one background picture on a background thread and return its PNG bytes: read the
/// source, then let the media cache decode-and-store it at
/// [`GROUP_BACKGROUND_MAX_SIDE`]. The disk entry lands even if the pane has stopped caring by
/// the time the job finishes; the model decides whether the picture is still wanted.
fn produce_group_background(
    cache: &ThumbnailCache,
    disk: &Path,
    max_side: u32,
) -> Result<Vec<u8>, String> {
    let bytes =
        read_regular(disk, MAX_ATTACHMENT_BYTES).map_err(|e| format!("{}: {e}", disk.display()))?;
    let path = cache
        .get_or_create(&bytes, max_side)
        .map_err(|e| format!("{e:?}"))?;
    std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
}

impl RootView {
    /// A vault opened in this window: build this surface's background cache handle and start
    /// with fresh request state.
    pub(super) fn group_background_vault_opened(&mut self) {
        self.group_backgrounds = GroupBackgroundManager::open(self.vault_root.clone());
    }

    /// No vault any more: drop the cache handle and every remembered picture.
    pub(super) fn group_background_vault_closed(&mut self) {
        self.group_backgrounds = GroupBackgroundManager::empty();
    }

    /// A watcher batch says this path changed on disk: forget its picture, its failure and
    /// its in-flight mark, so the next draw asks again at the new fingerprint — the tree
    /// thumbnails' invalidation, applied where the watcher batch is pumped.
    pub(super) fn invalidate_group_backgrounds(&mut self, path: &str) {
        self.group_backgrounds.model.invalidate(path);
    }

    /// The ready picture for the group background at `path` (a resolved vault-relative
    /// source, [`group_background_source`]), asking for one when there is none yet. The
    /// picture bytes come from the in-memory ready map (the job read them back from the
    /// cache file); rendering never re-reads or re-hashes the source. `None` — not ready
    /// yet, failed, ineligible, or no vault — is the group's plain fill, exactly as today.
    pub(super) fn group_background_picture(
        &mut self,
        path: &str,
        cx: &mut Context<Self>,
    ) -> Option<Arc<Vec<u8>>> {
        if self.group_backgrounds.root.as_os_str().is_empty() || !group_background_eligible(path) {
            return None;
        }
        if let Some(bytes) = self
            .group_backgrounds
            .model
            .ready_for(path, GROUP_BACKGROUND_MAX_SIDE)
        {
            return Some(bytes);
        }
        self.want_group_background(path, cx);
        None
    }

    /// Start the one decode this key is allowed, on the background executor, when the model
    /// says to. A missing file asks under the `(0, 0)` sentinel fingerprint instead of
    /// returning unkeyed (the tree manager's silent return): the job's read fails, the model
    /// negative-caches that key, and the outcome logs once — while a file that appears later
    /// stats to a real fingerprint and is asked for afresh. Past the model's in-flight cap
    /// the want defers and the next frame retries; a failed key never re-decodes until its
    /// fingerprint changes or the watcher invalidates it. The job body is wrapped in
    /// `catch_unwind` so a decoder panic degrades to the plain fill instead of unwinding into
    /// the executor; every outcome is logged once, here at the apply, as `group-background
    /// ready {path}` / `group-background failed {path}: {reason}`.
    fn want_group_background(&mut self, path: &str, cx: &mut Context<Self>) {
        let disk = self.vault_root.join(path);
        let fingerprint = fingerprint_of(&disk).unwrap_or(crate::thumbnail::ThumbFingerprint {
            len: 0,
            modified_ns: 0,
        });
        let key = crate::thumbnail::ThumbnailKey {
            path: path.to_string(),
            max_side: GROUP_BACKGROUND_MAX_SIDE,
            fingerprint,
        };
        if !matches!(
            self.group_backgrounds.model.want(&key),
            crate::thumbnail::WantOutcome::Start
        ) {
            return;
        }
        let cache = self.group_backgrounds.cache.clone();
        let task = cx.background_executor().spawn(async move {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                produce_group_background(&cache, &disk, GROUP_BACKGROUND_MAX_SIDE)
            }));
            match outcome {
                Ok(Ok(bytes)) => GroupBackgroundJob::Ready(bytes),
                Ok(Err(reason)) => GroupBackgroundJob::Failed(reason),
                Err(_) => {
                    GroupBackgroundJob::Failed("the group background job panicked".to_string())
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let outcome = task.await;
            this.update(cx, |this, cx| {
                match outcome {
                    GroupBackgroundJob::Ready(bytes) => {
                        this.group_backgrounds
                            .model
                            .complete_ready(&key, Arc::new(bytes));
                        this.log
                            .event("group-background", &format!("ready {}", key.path));
                    }
                    GroupBackgroundJob::Failed(reason) => {
                        this.group_backgrounds.model.complete_failed(&key);
                        this.log.event(
                            "group-background",
                            &format!("failed {}: {reason}", key.path),
                        );
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}
