//! The file tree's thumbnail request state, headless (REQ-IMG-5). The window
//! (`window/thumbnail.rs`) holds one of these, asks for a picture with
//! [`ThumbnailModel::want`] when a row is drawn, runs the decoding on its background executor, and
//! reports the outcome back; [`ThumbnailModel::ready_for`] is what the row draws. Nothing here
//! touches GPUI, the disk or a decoder, so the request discipline is testable without a window —
//! the `filetree.rs` / `graphfilter.rs` split. The disk cache itself lives in `media`
//! (`ThumbnailCache`); this model only tracks who asked for what, in memory.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

/// At most this many thumbnail decodes run at once. Past the cap `want` defers — the key stays
/// pending and the next frame's `want` retries — rather than failing, so refusal costs nothing
/// user-visible (the D322 cap-and-refuse shape, softened for ambient chrome).
pub const MAX_THUMBNAIL_IN_FLIGHT: usize = 8;

/// At most this many finished thumbnail pictures are kept in memory, oldest first out. Tree
/// scrolling through a large vault must not pin every picture ever seen in RAM; an evicted entry
/// is simply made again from the disk cache next time its row is drawn.
pub const MAX_READY_THUMBNAILS: usize = 256;

/// The size bucket a row's picture is made at, for a UI scale: the display slot is about 24 px, so
/// the bucket is 48 (2x) rounded up through powers of two until it covers `24 * ui_scale` — 48 up
/// to a 2x scale, 96 beyond it (the scale setting itself is already clamped to at most 3x).
/// Bucketing keeps one scale change from minting a fresh cache entry per possible scale value.
pub fn thumbnail_bucket(ui_scale: f32) -> u32 {
    let needed = if ui_scale.is_finite() && ui_scale > 0.0 {
        (24.0 * ui_scale).ceil() as u32
    } else {
        0
    };
    let mut bucket = 48u32;
    while bucket < needed {
        bucket = bucket.saturating_mul(2);
    }
    bucket
}

/// Cheap stat fields identifying one version of a file's bytes, taken when the picture is asked
/// for. A same-size edit with a preserved mtime can still collide here, which is why the window
/// also invalidates explicitly when its file watcher reports a change; the decode job itself
/// hashes the bytes it actually read, so a mid-job change lands in the disk cache under the old
/// key and the next want with the new fingerprint makes the new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ThumbFingerprint {
    /// The file's length in bytes.
    pub len: u64,
    /// The file's modification time, nanoseconds since the Unix epoch (0 when unknown).
    pub modified_ns: u64,
}

/// One thumbnail request: a vault path, a size bucket, and the fingerprint it was asked at.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ThumbnailKey {
    /// Vault path, `/`-separated.
    pub path: String,
    /// Long edge of the cached picture, a [`thumbnail_bucket`].
    pub max_side: u32,
    /// The file version the request was made for.
    pub fingerprint: ThumbFingerprint,
}

/// What [`ThumbnailModel::want`] decided.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WantOutcome {
    /// The picture is ready; draw [`ThumbnailModel::ready_for`].
    Ready,
    /// A decode for exactly this key is already running; ask again later.
    InFlight,
    /// This exact file version already failed; draw the placeholder and do not retry until the
    /// file changes (a new fingerprint) or the path is invalidated.
    Failed,
    /// Start a decode now; the model has recorded the key as in flight.
    Start,
    /// Too many decodes are already running; nothing was recorded, so the next `want` retries.
    Deferred,
}

/// The request state of one window's tree thumbnails: what is ready (bounded, below), what is
/// being decoded, and what already failed for the version it was asked at.
#[derive(Clone, Debug, Default)]
pub struct ThumbnailModel {
    ready: HashMap<ThumbnailKey, Arc<Vec<u8>>>,
    /// Ready keys oldest first, for eviction.
    ready_order: VecDeque<ThumbnailKey>,
    in_flight: HashSet<ThumbnailKey>,
    /// Negative cache, in memory only and never on disk: a transient failure retries next session.
    failed: HashSet<ThumbnailKey>,
}

impl ThumbnailModel {
    /// An empty model.
    pub fn new() -> ThumbnailModel {
        ThumbnailModel::default()
    }

    /// Ask for the picture of `key`'s file at `key`'s bucket. One request per key is made while
    /// it is in flight; a failed key stays failed until its fingerprint changes; past the
    /// in-flight cap the answer is [`WantOutcome::Deferred`] and nothing is recorded.
    pub fn want(&mut self, key: &ThumbnailKey) -> WantOutcome {
        if self.ready.contains_key(key) {
            return WantOutcome::Ready;
        }
        if self.failed.contains(key) {
            return WantOutcome::Failed;
        }
        if self.in_flight.contains(key) {
            return WantOutcome::InFlight;
        }
        if self.in_flight.len() >= MAX_THUMBNAIL_IN_FLIGHT {
            return WantOutcome::Deferred;
        }
        self.in_flight.insert(key.clone());
        WantOutcome::Start
    }

    /// The finished picture for exactly `key`, when it is ready.
    pub fn ready(&self, key: &ThumbnailKey) -> Option<&Arc<Vec<u8>>> {
        self.ready.get(key)
    }

    /// The finished picture for a path at a bucket, whatever fingerprint it was made at — the
    /// fast path a tree row draws from, so rendering never re-stats or re-reads the source. At
    /// most one fingerprint per (path, bucket) is kept (see [`ThumbnailModel::complete_ready`]),
    /// so this is unambiguous; a changed file replaces it when its new picture lands, or at once
    /// when the window invalidates the path on a watcher batch.
    pub fn ready_for(&self, path: &str, max_side: u32) -> Option<Arc<Vec<u8>>> {
        self.ready
            .iter()
            .find(|(key, _)| key.path == path && key.max_side == max_side)
            .map(|(_, bytes)| Arc::clone(bytes))
    }

    /// Record a finished decode. Returns false when the key is no longer in flight — it was
    /// invalidated while the job ran — in which case the picture is dropped here (its disk-cache
    /// entry has still landed, made by the job itself). A ready picture replaces any older
    /// fingerprint's picture for the same path and bucket.
    pub fn complete_ready(&mut self, key: &ThumbnailKey, bytes: Arc<Vec<u8>>) -> bool {
        if !self.in_flight.remove(key) {
            return false;
        }
        self.ready.retain(|existing, _| {
            !(existing.path == key.path && existing.max_side == key.max_side && existing != key)
        });
        self.ready_order.retain(|existing| {
            !(existing.path == key.path && existing.max_side == key.max_side && existing != key)
        });
        self.failed.remove(key);
        self.ready.insert(key.clone(), bytes);
        self.ready_order.push_back(key.clone());
        while self.ready.len() > MAX_READY_THUMBNAILS {
            let Some(oldest) = self.ready_order.pop_front() else {
                break;
            };
            self.ready.remove(&oldest);
        }
        true
    }

    /// Record a failed decode: the key is negative-cached in memory until its fingerprint
    /// changes or the path is invalidated. Returns false for a stale completion (see
    /// [`ThumbnailModel::complete_ready`]).
    pub fn complete_failed(&mut self, key: &ThumbnailKey) -> bool {
        if !self.in_flight.remove(key) {
            return false;
        }
        self.failed.insert(key.clone());
        true
    }

    /// Forget everything known about `path` — ready pictures, failures and in-flight marks — so
    /// the next want makes a fresh request. Called when the file watcher reports the path
    /// changed, which size+mtime alone could miss (a same-size edit with a preserved mtime).
    /// A job still running for the path completes as a stale completion and is dropped here.
    pub fn invalidate(&mut self, path: &str) {
        self.ready.retain(|key, _| key.path != path);
        self.ready_order.retain(|key| key.path != path);
        self.failed.retain(|key| key.path != path);
        self.in_flight.retain(|key| key.path != path);
    }

    /// Decodes currently running (or awaiting their outcome).
    pub fn in_flight(&self) -> usize {
        self.in_flight.len()
    }

    /// Finished pictures currently kept in memory.
    pub fn ready_count(&self) -> usize {
        self.ready.len()
    }
}
