//! The render service for blocks (6.18.12 WP 8, REQ-BLK-3, 6.10).
//!
//! A block is drawn off the interface thread: a request returns at once, the work runs on its own
//! thread, and the finished output is collected by [`RenderService::poll`] from the interface's
//! own loop. A block that takes longer than the timeout (REQ-BLK-3, default
//! [`DEFAULT_BLOCK_TIMEOUT`], the setting `blocks.timeout_ms`) is stopped by setting its cancel
//! flag, and it shows an error instead. The work sees the flag through the `&AtomicBool` it is
//! given, which is the `cancel` of [`RenderContext`](crate::block::RenderContext). A panic inside
//! the work becomes an error for that block; it never reaches the interface thread.
//!
//! [`BlockRenderer`] puts the cache and the service together for the editor: `want` asks for a
//! block once, `pump` moves finished outputs into the cache, and `display` says what to draw now:
//! the output, the output with a "refreshing" mark while a newer one is on its way (REQ-BLK-3,
//! `Lookup::Stale`), or a placeholder.
//!
//! Nothing here reads the note, writes a file or opens the network. The work is a closure the
//! caller builds from owned copies of what it needs, so this module has no knowledge of the kinds.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use crate::block::{
    BlockCache, BlockFailure, BlockKey, BlockOutput, DEFAULT_BLOCK_TIMEOUT, Lookup,
};
use crate::common::BlockError;

/// A handle for a submitted job.
pub type JobId = u64;

/// A job that ended: its output (an error for a timeout or a panic) and whether it timed out.
#[derive(Clone, Debug, PartialEq)]
pub struct JobReport {
    /// The job.
    pub id: JobId,
    /// The cache key it was submitted for.
    pub key: BlockKey,
    /// What to draw.
    pub output: BlockOutput,
    /// Whether the job was stopped for taking too long.
    pub timed_out: bool,
}

/// The error a block shows when its drawing took longer than the timeout (REQ-BLK-3).
pub fn timeout_output(kind: &str, source: &str, timeout: Duration) -> BlockOutput {
    BlockOutput::Error(BlockFailure {
        kind: kind.to_string(),
        error: BlockError::whole(format!(
            "drawing took longer than {} ms and was stopped; raise blocks.timeout_ms to allow more time",
            timeout.as_millis()
        )),
        source: source.to_string(),
    })
}

/// The error a block shows when its drawing failed inside the renderer (a panic).
pub fn panic_output(kind: &str, source: &str) -> BlockOutput {
    BlockOutput::Error(BlockFailure {
        kind: kind.to_string(),
        error: BlockError::whole(
            "drawing failed inside the renderer; the rest of the note is unaffected",
        ),
        source: source.to_string(),
    })
}

struct Running {
    key: BlockKey,
    kind: String,
    source: String,
    started: Instant,
    cancel: Arc<AtomicBool>,
}

struct Done {
    id: JobId,
    output: BlockOutput,
}

/// Runs block work on worker threads with a timeout and cancellation (REQ-BLK-3).
pub struct RenderService {
    timeout: Duration,
    next: JobId,
    running: HashMap<JobId, Running>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
}

impl RenderService {
    /// A service whose jobs time out after `timeout`.
    pub fn new(timeout: Duration) -> RenderService {
        let (tx, rx) = channel();
        RenderService {
            timeout,
            next: 1,
            running: HashMap::new(),
            tx,
            rx,
        }
    }

    /// A service with the default timeout of [`DEFAULT_BLOCK_TIMEOUT`] (2 s).
    pub fn with_default_timeout() -> RenderService {
        RenderService::new(DEFAULT_BLOCK_TIMEOUT)
    }

    /// The timeout in force.
    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    /// Change the timeout for jobs submitted from now on (the setting `blocks.timeout_ms`).
    pub fn set_timeout(&mut self, timeout: Duration) {
        self.timeout = timeout;
    }

    /// Start `work` on its own thread and return at once. `work` receives the cancel flag; it
    /// should look at it between steps and stop when it is set.
    pub fn submit(
        &mut self,
        key: BlockKey,
        kind: &str,
        source: &str,
        work: impl FnOnce(&AtomicBool) -> BlockOutput + Send + 'static,
    ) -> JobId {
        let id = self.next;
        self.next += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let tx = self.tx.clone();
        let (kind_owned, source_owned) = (kind.to_string(), source.to_string());
        // If no thread can start, the job is never reported and `poll` times it out.
        let _ = thread::Builder::new()
            .name(format!("block-{id}"))
            .spawn(move || {
                let output = match catch_unwind(AssertUnwindSafe(|| work(&flag))) {
                    Ok(output) => output,
                    Err(_) => panic_output(&kind_owned, &source_owned),
                };
                // The receiver may be gone when the note was closed; that is fine.
                let _ = tx.send(Done { id, output });
            });
        self.running.insert(
            id,
            Running {
                key,
                kind: kind.to_string(),
                source: source.to_string(),
                started: Instant::now(),
                cancel,
            },
        );
        id
    }

    /// Jobs that finished or timed out since the last call, in completion order, with timed-out
    /// jobs last. Never blocks. `now` is the reading the timeouts are measured against.
    pub fn poll(&mut self, now: Instant) -> Vec<JobReport> {
        let mut reports = Vec::new();
        while let Ok(done) = self.rx.try_recv() {
            if let Some(r) = self.running.remove(&done.id) {
                reports.push(JobReport {
                    id: done.id,
                    key: r.key,
                    output: done.output,
                    timed_out: false,
                });
            }
        }
        let mut overdue: Vec<JobId> = self
            .running
            .iter()
            .filter(|(_, r)| now.saturating_duration_since(r.started) >= self.timeout)
            .map(|(id, _)| *id)
            .collect();
        overdue.sort_unstable();
        for id in overdue {
            if let Some(r) = self.running.remove(&id) {
                r.cancel.store(true, Ordering::SeqCst);
                let output = timeout_output(&r.kind, &r.source, self.timeout);
                reports.push(JobReport {
                    id,
                    key: r.key,
                    output,
                    timed_out: true,
                });
            }
        }
        reports
    }

    /// Stop a job: its flag is set, and its result, if one comes, is dropped.
    pub fn cancel(&mut self, id: JobId) {
        if let Some(r) = self.running.remove(&id) {
            r.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// Jobs still running.
    pub fn in_flight(&self) -> usize {
        self.running.len()
    }
}

/// What to draw for a block now (6.18.12 WP 8).
#[derive(Debug, PartialEq)]
pub enum Display<'a> {
    /// The output for exactly this key.
    Ready(&'a BlockOutput),
    /// An output for the same source under another theme, width, index version or day, shown with
    /// the "refreshing" mark until the new one arrives (REQ-BLK-3).
    Refreshing(&'a BlockOutput),
    /// Nothing yet: draw the placeholder.
    Placeholder,
}

/// The cache and the service together, for the editor (REQ-BLK-3).
pub struct BlockRenderer {
    service: RenderService,
    cache: BlockCache,
    waiting: HashMap<BlockKey, JobId>,
}

impl BlockRenderer {
    /// A renderer with `timeout` and a cache of `capacity` outputs.
    pub fn new(timeout: Duration, capacity: usize) -> BlockRenderer {
        BlockRenderer {
            service: RenderService::new(timeout),
            cache: BlockCache::new(capacity),
            waiting: HashMap::new(),
        }
    }

    /// Change the drawing timeout, for the next render. Used when the settings are read after the window opens.
    pub fn set_timeout(&mut self, timeout: Duration) {
        self.service.set_timeout(timeout);
    }

    /// Ask for the block once. Returns true when a job was started. Nothing is started for a key
    /// that is cached, or that is already being drawn.
    pub fn want(
        &mut self,
        key: BlockKey,
        kind: &str,
        source: &str,
        work: impl FnOnce(&AtomicBool) -> BlockOutput + Send + 'static,
    ) -> bool {
        if matches!(self.cache.lookup(&key), Lookup::Fresh(_)) || self.waiting.contains_key(&key) {
            return false;
        }
        let id = self.service.submit(key.clone(), kind, source, work);
        self.waiting.insert(key, id);
        true
    }

    /// Move finished and timed-out outputs into the cache. Returns true when something arrived,
    /// so the interface knows to draw again.
    pub fn pump(&mut self, now: Instant) -> bool {
        let reports = self.service.poll(now);
        let changed = !reports.is_empty();
        for report in reports {
            self.waiting.remove(&report.key);
            self.cache.insert(report.key, report.output);
        }
        changed
    }

    /// What to draw for `key` now.
    pub fn display(&mut self, key: &BlockKey) -> Display<'_> {
        match self.cache.lookup(key) {
            Lookup::Fresh(o) => Display::Ready(o),
            Lookup::Stale(o) => Display::Refreshing(o),
            Lookup::Miss => Display::Placeholder,
        }
    }

    /// Jobs being drawn.
    pub fn in_flight(&self) -> usize {
        self.waiting.len()
    }

    /// Stop everything being drawn, for example when the note is closed.
    pub fn cancel_all(&mut self) {
        for (_, id) in self.waiting.drain() {
            self.service.cancel(id);
        }
    }
}
