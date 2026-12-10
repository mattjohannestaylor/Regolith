//! The render service: requests return at once, a worker pool renders, results are cached by content,
//! theme and backend, and a backend that is too slow costs a timeout error, not a stuck service.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::contract::{
    DiagramService, DiagramSource, ErrorKind, RenderError, RenderEvent, RenderRequest, Rendered,
    Renderer, ServiceOptions, ServiceStats, Snippet, Theme, Ticket,
};

const META_MARK: &str = "<!-- regolith:";

struct Job {
    ticket: Ticket,
    request: RenderRequest,
    key: String,
}

struct Done {
    ticket: Ticket,
    request: RenderRequest,
    key: String,
    result: Result<Rendered, RenderError>,
}

struct Service {
    backend: Arc<dyn Renderer>,
    options: ServiceOptions,
    jobs: Option<Sender<Job>>,
    results: Receiver<Done>,
    ready: Vec<RenderEvent>,
    memory: HashMap<String, Rendered>,
    known: Vec<DiagramSource>,
    next_ticket: u64,
    stats: ServiceStats,
}

fn fnv(parts: &[&[u8]]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in parts {
        for b in *p {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h ^= 0xff;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

pub(crate) fn key_of(source: &DiagramSource, theme: &Theme, backend: &str) -> String {
    let (kind, text, display) = match source {
        DiagramSource::Mermaid(s) => ("mermaid", s.as_str(), ""),
        DiagramSource::Math { tex, display } => (
            "math",
            tex.as_str(),
            if *display { "display" } else { "inline" },
        ),
    };
    format!(
        "{:016x}",
        fnv(&[
            kind.as_bytes(),
            text.as_bytes(),
            display.as_bytes(),
            theme.id.as_bytes(),
            theme.foreground.as_bytes(),
            theme.background.as_bytes(),
            backend.as_bytes(),
        ])
    )
}

fn timeout_error(ms: u64) -> RenderError {
    RenderError {
        kind: ErrorKind::Timeout,
        message: format!("rendering took longer than {ms} ms"),
        line: None,
        column: None,
    }
}

fn render_with_timeout(
    backend: &Arc<dyn Renderer>,
    request: &RenderRequest,
    timeout_ms: u64,
) -> Result<Rendered, RenderError> {
    let (tx, rx) = channel();
    let backend = backend.clone();
    let request = request.clone();
    // The render runs on its own thread so that a slow one can be given up on; its late result is dropped.
    let spawned = std::thread::Builder::new()
        .name("regolith-diagram".to_string())
        .spawn(move || {
            let result = match &request.source {
                DiagramSource::Mermaid(s) => backend.render_mermaid(s, &request.theme),
                DiagramSource::Math { tex, display } => {
                    backend.render_math(tex, *display, &request.theme)
                }
            };
            let _ = tx.send(result);
        });
    if spawned.is_err() {
        return Err(RenderError {
            kind: ErrorKind::Internal,
            message: "could not start a render thread".to_string(),
            line: None,
            column: None,
        });
    }
    match rx.recv_timeout(Duration::from_millis(timeout_ms)) {
        Ok(r) => r,
        Err(RecvTimeoutError::Timeout) => Err(timeout_error(timeout_ms)),
        // The render thread ended without sending: the backend panicked (or otherwise stopped).
        // That is an internal failure, not a timeout; saying so keeps a crash from looking slow.
        Err(RecvTimeoutError::Disconnected) => Err(RenderError {
            kind: ErrorKind::Internal,
            message: "the render backend stopped unexpectedly".to_string(),
            line: None,
            column: None,
        }),
    }
}

pub(crate) fn create(
    backend: Arc<dyn Renderer>,
    options: ServiceOptions,
) -> Box<dyn DiagramService> {
    let (job_tx, job_rx) = channel::<Job>();
    let (done_tx, done_rx) = channel::<Done>();
    let job_rx = Arc::new(Mutex::new(job_rx));
    for i in 0..options.workers.max(1) {
        let rx = job_rx.clone();
        let tx = done_tx.clone();
        let backend = backend.clone();
        let timeout = options.timeout_ms;
        let _ = std::thread::Builder::new()
            .name(format!("regolith-diagram-worker-{i}"))
            .spawn(move || {
                loop {
                    let job = match rx.lock() {
                        Ok(guard) => guard.recv(),
                        Err(_) => return,
                    };
                    let Ok(job) = job else { return };
                    let result = render_with_timeout(&backend, &job.request, timeout);
                    if tx
                        .send(Done {
                            ticket: job.ticket,
                            request: job.request,
                            key: job.key,
                            result,
                        })
                        .is_err()
                    {
                        return;
                    }
                }
            });
    }
    Box::new(Service {
        backend,
        options,
        jobs: Some(job_tx),
        results: done_rx,
        ready: Vec::new(),
        memory: HashMap::new(),
        known: Vec::new(),
        next_ticket: 1,
        stats: ServiceStats::default(),
    })
}

fn encode(r: &Rendered) -> String {
    let baseline = r.baseline.map_or("-".to_string(), |b| format!("{b:?}"));
    format!(
        "{}\n{META_MARK}{:?}:{:?}:{baseline} -->\n",
        r.svg, r.width, r.height
    )
}

fn decode(text: &str) -> Option<Rendered> {
    let at = text.rfind(META_MARK)?;
    let svg = text[..at].trim_end().to_string();
    let meta = text[at + META_MARK.len()..]
        .trim()
        .strip_suffix("-->")?
        .trim();
    let mut parts = meta.split(':');
    let width = parts.next()?.parse().ok()?;
    let height = parts.next()?.parse().ok()?;
    let baseline = match parts.next()? {
        "-" => None,
        b => Some(b.parse().ok()?),
    };
    svg.starts_with("<svg").then_some(Rendered {
        svg,
        width,
        height,
        baseline,
    })
}

impl Service {
    fn disk_file(&self, key: &str) -> Option<PathBuf> {
        self.options
            .cache_dir
            .as_ref()
            .map(|d| d.join(format!("{key}.svg")))
    }

    fn lookup(&self, key: &str) -> Option<Rendered> {
        if let Some(r) = self.memory.get(key) {
            return Some(r.clone());
        }
        let file = self.disk_file(key)?;
        decode(&std::fs::read_to_string(file).ok()?)
    }

    fn store(&mut self, key: &str, r: &Rendered) {
        self.memory.insert(key.to_string(), r.clone());
        if let Some(file) = self.disk_file(key)
            && let Some(dir) = file.parent()
            && std::fs::create_dir_all(dir).is_ok()
        {
            let tmp = dir.join(format!(".{key}.tmp"));
            if std::fs::write(&tmp, encode(r)).is_ok() {
                let _ = std::fs::rename(&tmp, &file);
            }
        }
    }

    fn submit(&mut self, request: RenderRequest) -> Ticket {
        let ticket = Ticket(self.next_ticket);
        self.next_ticket += 1;
        if !self.known.contains(&request.source) {
            self.known.push(request.source.clone());
        }
        let key = key_of(&request.source, &request.theme, &self.backend.name());
        if let Some(hit) = self.lookup(&key) {
            self.memory.insert(key, hit.clone());
            self.stats.cache_hits += 1;
            self.ready.push(RenderEvent {
                ticket,
                theme_id: request.theme.id.clone(),
                source: request.source,
                result: Ok(hit),
            });
            return ticket;
        }
        if let Some(tx) = &self.jobs
            && tx
                .send(Job {
                    ticket,
                    request: request.clone(),
                    key,
                })
                .is_err()
        {
            self.ready.push(RenderEvent {
                ticket,
                theme_id: request.theme.id,
                source: request.source,
                result: Err(RenderError {
                    kind: ErrorKind::Internal,
                    message: "the render workers are gone".to_string(),
                    line: None,
                    column: None,
                }),
            });
        }
        ticket
    }
}

impl DiagramService for Service {
    fn request(&mut self, request: RenderRequest) -> Ticket {
        self.submit(request)
    }

    fn poll(&mut self) -> Vec<RenderEvent> {
        let mut out = std::mem::take(&mut self.ready);
        while let Ok(done) = self.results.try_recv() {
            match &done.result {
                Ok(r) => {
                    self.stats.renders += 1;
                    let r = r.clone();
                    self.store(&done.key, &r);
                }
                Err(_) => self.stats.failures += 1,
            }
            out.push(RenderEvent {
                ticket: done.ticket,
                theme_id: done.request.theme.id,
                source: done.request.source,
                result: done.result,
            });
        }
        out
    }

    fn cached(&self, source: &DiagramSource, theme: &Theme) -> Option<Rendered> {
        self.lookup(&key_of(source, theme, &self.backend.name()))
    }

    fn theme_changed(&mut self, theme: &Theme) -> Vec<Ticket> {
        let sources = self.known.clone();
        sources
            .into_iter()
            .map(|source| {
                self.submit(RenderRequest {
                    source,
                    theme: theme.clone(),
                })
            })
            .collect()
    }

    fn stats(&self) -> ServiceStats {
        self.stats
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        // Closing the job channel lets the workers end.
        self.jobs = None;
    }
}

pub(crate) fn palette() -> Vec<Snippet> {
    let s = |name: &str, starter: &str| Snippet {
        name: name.to_string(),
        starter: starter.to_string(),
    };
    vec![
        s(
            "Flowchart",
            "flowchart TD\n    A[Start] --> B{Decision}\n    B -->|Yes| C[Do it]\n    B -->|No| D[Skip]\n",
        ),
        s(
            "Sequence",
            "sequenceDiagram\n    Alice->>Bob: Hello\n    Bob-->>Alice: Hi there\n",
        ),
        s(
            "Class",
            "classDiagram\n    class Animal {\n        +String name\n        +speak()\n    }\n    Animal <|-- Dog\n",
        ),
        s(
            "State",
            "stateDiagram-v2\n    [*] --> Idle\n    Idle --> Running\n    Running --> [*]\n",
        ),
        s(
            "Entity-relationship",
            "erDiagram\n    CUSTOMER ||--o{ ORDER : places\n    ORDER ||--|{ LINE_ITEM : contains\n",
        ),
        s(
            "Gantt",
            "gantt\n    title Plan\n    dateFormat YYYY-MM-DD\n    section Work\n    First task :a1, 2026-01-01, 7d\n",
        ),
        s(
            "Pie",
            "pie title Pets\n    \"Dogs\" : 3\n    \"Cats\" : 2\n",
        ),
        s(
            "User journey",
            "journey\n    title My day\n    section Morning\n      Wake up: 3: Me\n",
        ),
        s(
            "Git graph",
            "gitGraph\n    commit\n    branch feature\n    commit\n    checkout main\n    merge feature\n",
        ),
        s(
            "Mindmap",
            "mindmap\n  root((Topic))\n    Idea one\n    Idea two\n",
        ),
        s(
            "Timeline",
            "timeline\n    title History\n    2026 : Started\n    2027 : Shipped\n",
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_disk_form_keeps_the_numbers_beside_the_svg() {
        let r = Rendered {
            svg: "<svg></svg>".to_string(),
            width: 100.0,
            height: 50.5,
            baseline: Some(9.0),
        };
        assert_eq!(decode(&encode(&r)), Some(r));
        let no_baseline = Rendered {
            svg: "<svg/>".to_string(),
            width: 1.0,
            height: 2.0,
            baseline: None,
        };
        assert_eq!(decode(&encode(&no_baseline)), Some(no_baseline));
        assert_eq!(decode("not an svg"), None);
    }

    #[test]
    fn every_starter_is_small() {
        assert_eq!(palette().len(), 11);
        assert!(palette().iter().all(|s| s.starter.len() < 400));
    }
}
