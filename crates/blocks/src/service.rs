//! The render service for blocks (6.18.12 WP 8, REQ-BLK-3, 6.10).
//!
//! A block is drawn off the interface thread: a request returns at once, the work runs on its own
//! thread, and the finished output is collected by [`RenderService::poll`] from the interface's
//! own loop. A block that takes longer than the timeout (REQ-BLK-3, default
//! [`DEFAULT_BLOCK_TIMEOUT`], the setting `blocks.timeout_ms`) shows an error instead, and its cancel flag is set — but only work that checks the flag
//! actually stops, so a timed-out job's thread may run on detached (an orphan) until it
//! finishes, when its result is dropped. At most [`MAX_RENDER_THREADS`] threads run at once,
//! orphans included; past the cap, `submit` refuses the job with an error report and starts
//! no thread (Media 4, owner decision 2026-12-11). The work sees the flag through the
//! `&AtomicBool` it is given, which is the `cancel` of
//! [`RenderContext`](crate::block::RenderContext). A panic inside the work becomes an error
//! for that block; it never reaches the interface thread.
//!
//! [`BlockRenderer`] puts the cache and the service together for the editor: `want` asks for a
//! block once, `pump` moves finished outputs into the cache, and `display` says what to draw now:
//! the output, the output with a "refreshing" mark while a newer one is on its way (REQ-BLK-3,
//! `Lookup::Stale`), or a placeholder.
//!
//! Nothing here reads the note, writes a file or opens the network. The work is a closure the
//! caller builds from owned copies of what it needs, so this module has no knowledge of the kinds.

use std::collections::{HashMap, VecDeque};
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

/// The most render threads running at once, orphans included (Media 4, owner decision
/// 2026-12-11). Past the cap, `submit` refuses new work instead of spawning a thread.
pub const MAX_RENDER_THREADS: usize = 8;

/// The error a block shows when the render thread cap was already reached (Media 4).
pub fn refused_output(kind: &str, source: &str) -> BlockOutput {
    BlockOutput::Error(BlockFailure {
        kind: kind.to_string(),
        error: BlockError::whole(
            "drawing was refused because too many blocks are being drawn at once; edit the block to try again",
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
    /// Whether a thread actually started; a job whose thread could not start has no thread
    /// to orphan when it times out or is cancelled.
    spawned: bool,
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
    /// Threads still running detached after their job timed out or was cancelled.
    detached: usize,
    /// Refused-at-submit reports, delivered by the next `poll`.
    pending: VecDeque<JobReport>,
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
            detached: 0,
            pending: VecDeque::new(),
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
    /// should look at it between steps and stop when it is set. When [`MAX_RENDER_THREADS`]
    /// threads are already running (orphans included), the job is refused instead: no thread
    /// starts, and the next `poll` reports [`refused_output`].
    pub fn submit(
        &mut self,
        key: BlockKey,
        kind: &str,
        source: &str,
        work: impl FnOnce(&AtomicBool) -> BlockOutput + Send + 'static,
    ) -> JobId {
        let id = self.next;
        self.next += 1;
        if self.running.len() + self.detached >= MAX_RENDER_THREADS {
            self.pending.push_back(JobReport {
                id,
                key,
                output: refused_output(kind, source),
                timed_out: false,
            });
            return id;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancel);
        let tx = self.tx.clone();
        let (kind_owned, source_owned) = (kind.to_string(), source.to_string());
        // If no thread can start, the job is never reported and `poll` times it out.
        let spawned = thread::Builder::new()
            .name(format!("block-{id}"))
            .spawn(move || {
                let output = match catch_unwind(AssertUnwindSafe(|| work(&flag))) {
                    Ok(output) => output,
                    Err(_) => panic_output(&kind_owned, &source_owned),
                };
                // The receiver may be gone when the note was closed; that is fine.
                let _ = tx.send(Done { id, output });
            })
            .is_ok();
        self.running.insert(
            id,
            Running {
                key,
                kind: kind.to_string(),
                source: source.to_string(),
                started: Instant::now(),
                cancel,
                spawned,
            },
        );
        id
    }

    /// Jobs that finished or timed out since the last call, in completion order, with timed-out
    /// jobs last. Never blocks. `now` is the reading the timeouts are measured against.
    pub fn poll(&mut self, now: Instant) -> Vec<JobReport> {
        let mut reports: Vec<JobReport> = self.pending.drain(..).collect();
        while let Ok(done) = self.rx.try_recv() {
            if let Some(r) = self.running.remove(&done.id) {
                reports.push(JobReport {
                    id: done.id,
                    key: r.key,
                    output: done.output,
                    timed_out: false,
                });
            } else {
                // A detached thread finished; its result is dropped, as documented.
                self.detached = self.detached.saturating_sub(1);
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
                if r.spawned {
                    self.detached += 1;
                }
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
            if r.spawned {
                self.detached += 1;
            }
            r.cancel.store(true, Ordering::SeqCst);
        }
        self.pending.retain(|report| report.id != id);
    }

    /// Jobs still running.
    pub fn in_flight(&self) -> usize {
        self.running.len()
    }

    /// Whether a submit now would be refused.
    pub fn is_full(&self) -> bool {
        self.running.len() + self.detached >= MAX_RENDER_THREADS
    }
}

type Work = Box<dyn FnOnce(&AtomicBool) -> BlockOutput + Send>;

/// A block that waits for a free thread.
struct Queued {
    key: BlockKey,
    kind: String,
    source: String,
    work: Work,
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
    /// Blocks asked for while every thread was busy, first come first drawn (C9).
    queue: VecDeque<Queued>,
}

impl BlockRenderer {
    /// A renderer with `timeout` and a cache of `capacity` outputs.
    pub fn new(timeout: Duration, capacity: usize) -> BlockRenderer {
        BlockRenderer {
            service: RenderService::new(timeout),
            cache: BlockCache::new(capacity),
            waiting: HashMap::new(),
            queue: VecDeque::new(),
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
        if matches!(self.cache.lookup(&key), Lookup::Fresh(_))
            || self.waiting.contains_key(&key)
            || self.queue.iter().any(|queued| queued.key == key)
        {
            return false;
        }
        self.queue.push_back(Queued {
            key,
            kind: kind.to_string(),
            source: source.to_string(),
            work: Box::new(work),
        });
        self.start_queued();
        true
    }

    /// Start what waits while there is a free thread. When every thread belongs to a drawing that was
    /// given up, none will be free soon, and the service refuses the block with its reason.
    fn start_queued(&mut self) {
        while !self.service.is_full() || self.service.in_flight() == 0 {
            let Some(next) = self.queue.pop_front() else {
                return;
            };
            let id = self
                .service
                .submit(next.key.clone(), &next.kind, &next.source, next.work);
            self.waiting.insert(next.key, id);
        }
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
        self.start_queued();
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

    /// Blocks being drawn or waiting for a thread.
    pub fn in_flight(&self) -> usize {
        self.waiting.len() + self.queue.len()
    }

    /// Stop everything being drawn, for example when the note is closed.
    pub fn cancel_all(&mut self) {
        self.queue.clear();
        for (_, id) in self.waiting.drain() {
            self.service.cancel(id);
        }
    }
}
