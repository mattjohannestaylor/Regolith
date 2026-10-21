//! The extraction queue and its content-hash cache (REQ-OCR-1 to REQ-OCR-4).

use std::collections::HashMap;
use std::path::PathBuf;

use regolith_markdown_vault_core::VaultPath;

use crate::contract::{
    Backends, ExtractError, ExtractOptions, Extractor, JobEvent, JobId, JobOutcome, Priority,
    Progress, SkipReason, SourceKind, TextSource,
};

struct Job {
    id: JobId,
    path: VaultPath,
    kind: SourceKind,
    priority: Priority,
    seq: u64,
    cancelled: bool,
}

pub(crate) struct Queue {
    options: ExtractOptions,
    backends: Backends,
    jobs: Vec<Job>,
    next_id: u64,
    next_seq: u64,
    paused: bool,
    progress: Progress,
    texts: HashMap<VaultPath, String>,
    memory_cache: HashMap<String, String>,
}

pub(crate) fn create(options: ExtractOptions, backends: Backends) -> Result<Box<dyn Extractor>, ExtractError> {
    Ok(Box::new(Queue {
        options,
        backends,
        jobs: Vec::new(),
        next_id: 1,
        next_seq: 0,
        paused: false,
        progress: Progress::default(),
        texts: HashMap::new(),
        memory_cache: HashMap::new(),
    }))
}

fn fnv(bytes: &[u8], basis: u64) -> u64 {
    let mut h = basis;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// A 128-bit content digest, as hex.
fn digest(parts: &[&[u8]]) -> String {
    let (mut a, mut b) = (0xcbf2_9ce4_8422_2325u64, 0x84222325_cbf29ce4u64);
    for p in parts {
        a = fnv(p, a);
        b = fnv(p, b);
        a = fnv(&[0xff], a);
        b = fnv(&[0xfe], b);
    }
    format!("{a:016x}{b:016x}")
}

impl Queue {
    fn ocr_active(&self) -> bool {
        self.options.ocr_enabled && !self.options.languages.is_empty()
    }

    fn cache_file(&self, key: &str) -> Option<PathBuf> {
        self.options.cache_dir.as_ref().map(|d| d.join(format!("{key}.txt")))
    }

    fn cache_get(&self, key: &str) -> Option<String> {
        if let Some(t) = self.memory_cache.get(key) {
            return Some(t.clone());
        }
        let file = self.cache_file(key)?;
        std::fs::read_to_string(file).ok()
    }

    fn cache_put(&mut self, key: &str, text: &str) {
        if let Some(file) = self.cache_file(key) {
            if let Some(dir) = file.parent() {
                if std::fs::create_dir_all(dir).is_ok() {
                    let tmp = dir.join(format!(".{key}.tmp"));
                    if std::fs::write(&tmp, text).is_ok() {
                        let _ = std::fs::rename(&tmp, &file);
                    }
                }
            }
        } else {
            self.memory_cache.insert(key.to_string(), text.to_string());
        }
    }

    fn engine_key(&self, bytes: &[u8], kind: SourceKind) -> String {
        let langs = self.options.languages.join(",");
        let engine = self.backends.ocr.name();
        let flags = format!("{kind:?}:{}:{}", self.ocr_active(), self.options.render_dpi);
        digest(&[bytes, engine.as_bytes(), langs.as_bytes(), flags.as_bytes()])
    }

    fn work(&mut self, job: &Job) -> JobOutcome {
        if job.kind == SourceKind::Image && !self.ocr_active() {
            return JobOutcome::Skipped(SkipReason::OcrDisabled);
        }
        let bytes = match self.backends.files.read(&job.path) {
            Ok(b) => b,
            Err(e) => return JobOutcome::Failed(e),
        };
        let key = self.engine_key(&bytes, job.kind);
        if let Some(text) = self.cache_get(&key) {
            self.texts.insert(job.path.clone(), text);
            return JobOutcome::Done(TextSource::Cache);
        }
        let langs = self.options.languages.clone();
        let result: Result<(String, TextSource), ExtractError> = match job.kind {
            SourceKind::Image => self
                .backends
                .images
                .decode(&bytes)
                .and_then(|img| self.backends.ocr.recognize(&img, &langs))
                .map(|t| (t, TextSource::Ocr)),
            SourceKind::Pdf => (|| {
                let layer = self.backends.pdf.text_layer(&bytes)?;
                let mut used_ocr = false;
                let mut pages: Vec<String> = Vec::with_capacity(layer.len());
                for (i, text) in layer.into_iter().enumerate() {
                    if text.trim().is_empty() && self.ocr_active() {
                        let img = self.backends.pdf.render_page(&bytes, i, self.options.render_dpi)?;
                        pages.push(self.backends.ocr.recognize(&img, &langs)?);
                        used_ocr = true;
                    } else {
                        pages.push(text);
                    }
                }
                Ok((
                    pages.join("\n"),
                    if used_ocr { TextSource::Ocr } else { TextSource::TextLayer },
                ))
            })(),
        };
        match result {
            Ok((text, source)) => {
                self.cache_put(&key, &text);
                self.texts.insert(job.path.clone(), text);
                JobOutcome::Done(source)
            }
            Err(e) => JobOutcome::Failed(e),
        }
    }
}

impl Extractor for Queue {
    fn enqueue(&mut self, path: &VaultPath, kind: SourceKind, priority: Priority) -> JobId {
        if let Some(job) = self.jobs.iter_mut().find(|j| &j.path == path && !j.cancelled) {
            job.priority = job.priority.max(priority);
            return job.id;
        }
        let id = JobId(self.next_id);
        self.next_id += 1;
        let seq = self.next_seq;
        self.next_seq += 1;
        self.jobs.push(Job {
            id,
            path: path.clone(),
            kind,
            priority,
            seq,
            cancelled: false,
        });
        self.progress.queued += 1;
        id
    }

    fn prioritize(&mut self, path: &VaultPath) {
        for job in self.jobs.iter_mut().filter(|j| &j.path == path && !j.cancelled) {
            job.priority = Priority::Opened;
        }
    }

    fn run_next(&mut self) -> Option<JobEvent> {
        if self.paused {
            return None;
        }
        let at = self
            .jobs
            .iter()
            .enumerate()
            .min_by_key(|(_, j)| (std::cmp::Reverse(j.priority), j.seq))
            .map(|(i, _)| i)?;
        let job = self.jobs.remove(at);
        let outcome = if job.cancelled {
            JobOutcome::Cancelled
        } else {
            self.progress.queued -= 1;
            let outcome = self.work(&job);
            match &outcome {
                JobOutcome::Done(TextSource::Cache) => self.progress.from_cache += 1,
                JobOutcome::Done(_) => self.progress.done += 1,
                JobOutcome::Skipped(_) => self.progress.skipped += 1,
                JobOutcome::Failed(_) => self.progress.failed += 1,
                JobOutcome::Cancelled => {}
            }
            outcome
        };
        Some(JobEvent {
            id: job.id,
            path: job.path,
            outcome,
        })
    }

    fn pause(&mut self) {
        self.paused = true;
        self.progress.paused = true;
    }

    fn resume(&mut self) {
        self.paused = false;
        self.progress.paused = false;
    }

    fn cancel(&mut self, id: JobId) {
        if let Some(job) = self.jobs.iter_mut().find(|j| j.id == id && !j.cancelled) {
            job.cancelled = true;
            self.progress.queued -= 1;
            self.progress.cancelled += 1;
        }
    }

    fn cancel_all(&mut self) {
        for job in self.jobs.iter_mut().filter(|j| !j.cancelled) {
            job.cancelled = true;
            self.progress.queued -= 1;
            self.progress.cancelled += 1;
        }
    }

    fn progress(&self) -> Progress {
        self.progress
    }

    fn text(&self, path: &VaultPath) -> Option<String> {
        self.texts.get(path).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digests_depend_on_every_part() {
        assert_ne!(digest(&[b"a", b"bc"]), digest(&[b"ab", b"c"]));
        assert_eq!(digest(&[b"x"]), digest(&[b"x"]));
    }
}
