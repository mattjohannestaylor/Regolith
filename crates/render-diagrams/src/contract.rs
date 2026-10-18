//! The `render-diagrams` interface contract (task G0-5; REQ-DGM-1 to REQ-DGM-4). A compiling
//! sketch; prose and rationale are in `docs/contributor/interfaces/render-diagrams.md`.
//!
//! This crate has no workspace dependencies (section 4.2). It does not draw Mermaid or math itself:
//! a **backend** (`Renderer`) turns source text into SVG, and the **service** around it does what
//! the requirements ask of any backend: render off the calling thread, cache by content and theme,
//! time out, and report errors with a line, a column and the raw source (REQ-DGM-2). That is what
//! makes the backend replaceable (D11) and the behavior testable with a fake one.
//!
//! The cache holds SVG text only. A pre-rendered bitmap of a diagram is not allowed (REQ-DGM-1).

use std::path::PathBuf;
use std::sync::Arc;

/// Colors a rendering follows (REQ-DGM-4: glyph color follows the theme). Hex `#rrggbb`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Theme {
    /// A stable id such as `light` or `dark-high-contrast`. Part of the cache key.
    pub id: String,
    /// Text and line color.
    pub foreground: String,
    /// Background color.
    pub background: String,
}

/// What to render.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DiagramSource {
    /// The text of a ```` ```mermaid ```` fence.
    Mermaid(String),
    /// TeX math (REQ-DGM-4).
    Math {
        /// The TeX source, without delimiters.
        tex: String,
        /// Display math (a block) as opposed to inline.
        display: bool,
    },
}

/// A finished rendering.
#[derive(Clone, Debug, PartialEq)]
pub struct Rendered {
    /// The SVG document.
    pub svg: String,
    /// Width in layout units.
    pub width: f32,
    /// Height in layout units.
    pub height: f32,
    /// For inline math, the distance from the top to the text baseline, so the box lines up with the
    /// text around it (REQ-DGM-4). `None` for diagrams and display math.
    pub baseline: Option<f32>,
}

/// Why a rendering failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// The source is not valid.
    Syntax,
    /// The backend took longer than the timeout (REQ-DGM-2).
    Timeout,
    /// The diagram type or construct is not supported by the backend.
    Unsupported,
    /// The backend failed for another reason, including a panic.
    Internal,
}

/// A rendering error, shown with the raw source (REQ-DGM-2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderError {
    /// What kind.
    pub kind: ErrorKind,
    /// A plain-language message.
    pub message: String,
    /// 1-based line in the source, if known.
    pub line: Option<u32>,
    /// 1-based column in the source, if known.
    pub column: Option<u32>,
}

/// A rendering backend (D11). `mermaid-rs-renderer` and RaTeX are the candidates.
pub trait Renderer: Send + Sync {
    /// A stable name and version, part of the cache key so an upgrade re-renders.
    fn name(&self) -> String;

    /// Render a Mermaid diagram.
    fn render_mermaid(&self, source: &str, theme: &Theme) -> Result<Rendered, RenderError>;

    /// Render math.
    fn render_math(&self, tex: &str, display: bool, theme: &Theme)
    -> Result<Rendered, RenderError>;
}

/// A handle for a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Ticket(pub u64);

/// A request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RenderRequest {
    /// What to render.
    pub source: DiagramSource,
    /// With which colors.
    pub theme: Theme,
}

/// A finished request, as `poll` reports it.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderEvent {
    /// The request.
    pub ticket: Ticket,
    /// The source it was for, so an error can be shown with it (REQ-DGM-2).
    pub source: DiagramSource,
    /// The id of the theme it was for. A late result for an old theme is never mixed up with a new one.
    pub theme_id: String,
    /// The outcome.
    pub result: Result<Rendered, RenderError>,
}

/// Counts for tests and the status display.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ServiceStats {
    /// Times the backend was called.
    pub renders: usize,
    /// Requests answered from the cache.
    pub cache_hits: usize,
    /// Requests that ended in an error.
    pub failures: usize,
}

/// Service settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceOptions {
    /// Where SVGs are cached by content and theme (`.regolith/cache/diagrams`). `None` keeps the
    /// cache in memory only and writes nothing.
    pub cache_dir: Option<PathBuf>,
    /// Backend calls that may run at once. Default 2.
    pub workers: usize,
    /// Longest a single backend call may take, in milliseconds. Default 5,000.
    pub timeout_ms: u64,
}

impl Default for ServiceOptions {
    fn default() -> Self {
        ServiceOptions {
            cache_dir: None,
            workers: 2,
            timeout_ms: 5_000,
        }
    }
}

/// The rendering service (REQ-DGM-2).
pub trait DiagramService {
    /// Ask for a rendering. Returns at once, whatever the backend does: rendering happens off the
    /// calling thread. A request whose source and theme are cached completes without calling the
    /// backend.
    fn request(&mut self, request: RenderRequest) -> Ticket;

    /// Finished requests since the last call, in completion order. Never blocks.
    fn poll(&mut self) -> Vec<RenderEvent>;

    /// The cached rendering, if any, for `source` under `theme`. Never calls the backend.
    fn cached(&self, source: &DiagramSource, theme: &Theme) -> Option<Rendered>;

    /// The theme changed (REQ-DGM-2): request every distinct source asked for so far again under
    /// `theme`, and return the tickets in the order the sources were first requested.
    fn theme_changed(&mut self, theme: &Theme) -> Vec<Ticket>;

    /// Counts.
    fn stats(&self) -> ServiceStats;
}

/// Create the service around a backend.
///
/// Not implemented yet: Gate 1 task B10.
pub fn new_service(backend: Arc<dyn Renderer>, options: ServiceOptions) -> Box<dyn DiagramService> {
    let _ = (backend, options);
    todo!("B10: render-diagrams (Gate 1, section 8.5)")
}

/// The cache key of a source under a theme with a backend: 16 lowercase hex characters, the same
/// for the same inputs, different when the source, the theme id or the backend name differ. Pure.
///
/// Not implemented yet: Gate 1 task B10.
pub fn cache_key(source: &DiagramSource, theme: &Theme, backend_name: &str) -> String {
    let _ = (source, theme, backend_name);
    todo!("B10: render-diagrams (Gate 1, section 8.5)")
}

/// A starter for one diagram type, for the snippet palette (REQ-DGM-3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snippet {
    /// The name shown in the palette, such as `Flowchart`.
    pub name: String,
    /// The Mermaid source inserted: valid, small, and starting with the diagram's keyword.
    pub starter: String,
}

/// The palette: a starter for each major Mermaid type, in a fixed order (REQ-DGM-3): flowchart,
/// sequence, class, state, entity-relationship, gantt, pie, user journey, git graph, mindmap,
/// timeline. Pure.
///
/// Not implemented yet: Gate 1 task B10.
pub fn snippets() -> Vec<Snippet> {
    todo!("B10: render-diagrams (Gate 1, section 8.5)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_defaults_follow_the_spec() {
        let o = ServiceOptions::default();
        assert_eq!((o.workers, o.timeout_ms, o.cache_dir), (2, 5_000, None));
    }

    #[test]
    fn a_stats_value_starts_at_zero() {
        assert_eq!(
            ServiceStats::default(),
            ServiceStats {
                renders: 0,
                cache_hits: 0,
                failures: 0
            }
        );
    }
}
