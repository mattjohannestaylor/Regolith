//! The Mermaid backend (D11): `mermaid-rs-renderer`, pure Rust, SVG out. Compiled with the `mermaid`
//! feature. Written against its published API (`render_with_options`, `RenderOptions`, `Theme`),
//! not compiled. Math is not rendered yet (RaTeX is the candidate) and answers `Unsupported`.

use std::panic::{AssertUnwindSafe, catch_unwind};

use mermaid_rs_renderer::{RenderOptions, Theme as MermaidTheme, render_with_options};

use crate::contract::{ErrorKind, RenderError, Rendered, Renderer, Theme};

/// The backend's name and the version of the library, part of the cache key.
const BACKEND_NAME: &str = "mermaid-rs-renderer 0.3";

/// The largest Mermaid source, in bytes, sent to layout. Far above any real diagram (a flowchart of
/// ten thousand nodes is a few hundred kilobytes at most), and in the house style of the other
/// generous caps — the PDF outline's 100 000 items, the HTML layout's 50 000 operations: a source
/// past this is refused with a legible error before it can spend unbounded time or memory in layout,
/// which no caller timeout can reclaim once the renderer is running.
const MAX_SOURCE_BYTES: usize = 1_000_000;

/// The most lines a Mermaid source may have before layout. A diagram's declarations are made
/// line by line, so this bounds the nodes and edges layout can be asked to place at roughly the
/// PDF outline cap's order, whatever the byte size (many empty or one-word lines declare nothing
/// each, but 100 000 lines is still far above a real diagram).
const MAX_SOURCE_LINES: usize = 100_000;

/// The refusal for a source past the caps above: checked before the renderer is called, so layout
/// never starts on work it cannot finish. `Unsupported`, as the PDF backends answer a page too
/// large to render: the backend will not draw a source this size.
fn source_too_large(source: &str) -> Option<RenderError> {
    if source.len() > MAX_SOURCE_BYTES {
        return Some(RenderError {
            kind: ErrorKind::Unsupported,
            message: format!(
                "the diagram source is too large to draw: {} bytes (the limit is {MAX_SOURCE_BYTES})",
                source.len()
            ),
            line: None,
            column: None,
        });
    }
    let lines = source.lines().count();
    if lines > MAX_SOURCE_LINES {
        return Some(RenderError {
            kind: ErrorKind::Unsupported,
            message: format!(
                "the diagram source is too large to draw: {lines} lines (the limit is {MAX_SOURCE_LINES})"
            ),
            line: None,
            column: None,
        });
    }
    None
}

/// Renders Mermaid with `mermaid-rs-renderer`.
#[derive(Clone, Copy, Debug, Default)]
pub struct MermaidBackend;

/// Brightness of a `#rrggbb` color, 0 to 255; `None` if it is not that form.
fn brightness(hex: &str) -> Option<f32> {
    let h = hex.strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let channel = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok().map(f32::from);
    Some(0.299 * channel(0)? + 0.587 * channel(2)? + 0.114 * channel(4)?)
}

/// The Mermaid theme that fits the interface theme: dark on a dark background, otherwise the modern
/// light theme. The library does not take arbitrary colors, so the exact foreground is
/// best effort `[A]`.
fn mermaid_theme(theme: &Theme) -> MermaidTheme {
    match brightness(&theme.background) {
        Some(b) if b < 128.0 => MermaidTheme::dark(),
        _ => MermaidTheme::modern(),
    }
}

fn attribute(svg: &str, name: &str) -> Option<String> {
    let head_end = svg.find('>')?;
    let head = &svg[..head_end];
    let key = format!("{name}=\"");
    let at = head.find(&key)? + key.len();
    let rest = &head[at..];
    Some(rest[..rest.find('"')?].to_string())
}

fn number(text: &str) -> Option<f32> {
    let digits: String = text
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    digits.parse::<f32>().ok()
}

/// The size of an SVG document: its `viewBox`, else its `width` and `height`.
pub(crate) fn svg_size(svg: &str) -> Option<(f32, f32)> {
    if let Some(vb) = attribute(svg, "viewBox") {
        let parts: Vec<f32> = vb
            .split([' ', ','])
            .filter(|p| !p.is_empty())
            .filter_map(|p| p.parse::<f32>().ok())
            .collect();
        if parts.len() == 4 && parts[2] > 0.0 && parts[3] > 0.0 {
            return Some((parts[2], parts[3]));
        }
    }
    let w = number(&attribute(svg, "width")?)?;
    let h = number(&attribute(svg, "height")?)?;
    (w > 0.0 && h > 0.0).then_some((w, h))
}

/// A line number in an error message such as `line 3`, if there is one.
pub(crate) fn line_in(message: &str) -> Option<u32> {
    let at = message.to_lowercase().find("line ")? + 5;
    let digits: String = message[at..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse::<u32>().ok().filter(|n| *n > 0)
}

impl Renderer for MermaidBackend {
    fn name(&self) -> String {
        BACKEND_NAME.to_string()
    }

    fn render_mermaid(&self, source: &str, theme: &Theme) -> Result<Rendered, RenderError> {
        // The caps bound the source before any layout work starts; a caller-side timeout cannot
        // stop a layout already running, so this size check is what bounds the work.
        if let Some(error) = source_too_large(source) {
            return Err(error);
        }
        let options = RenderOptions {
            theme: mermaid_theme(theme),
            ..Default::default()
        };
        // Bad input can panic the renderer; that is an error to show, not a crash.
        let outcome = catch_unwind(AssertUnwindSafe(|| render_with_options(source, options)));
        let svg = match outcome {
            Ok(Ok(svg)) => svg,
            Ok(Err(e)) => {
                let message = e.to_string();
                let lower = message.to_lowercase();
                let kind = if lower.contains("unsupported") || lower.contains("not supported") {
                    ErrorKind::Unsupported
                } else {
                    ErrorKind::Syntax
                };
                return Err(RenderError {
                    kind,
                    line: line_in(&message),
                    column: None,
                    message,
                });
            }
            Err(_) => {
                return Err(RenderError {
                    kind: ErrorKind::Internal,
                    message: "the renderer failed on this diagram".to_string(),
                    line: None,
                    column: None,
                });
            }
        };
        let (width, height) = svg_size(&svg).ok_or_else(|| RenderError {
            kind: ErrorKind::Internal,
            message: "the rendered diagram has no size".to_string(),
            line: None,
            column: None,
        })?;
        Ok(Rendered {
            svg,
            width,
            height,
            baseline: None,
        })
    }

    fn render_math(
        &self,
        _tex: &str,
        _display: bool,
        _theme: &Theme,
    ) -> Result<Rendered, RenderError> {
        Err(RenderError {
            kind: ErrorKind::Unsupported,
            message: "math rendering is not available in this build".to_string(),
            line: None,
            column: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_sizes_come_from_the_view_box_or_the_attributes() {
        assert_eq!(
            svg_size("<svg viewBox=\"0 0 120.5 40\" xmlns=\"x\"><g/></svg>"),
            Some((120.5, 40.0))
        );
        assert_eq!(
            svg_size("<svg width=\"80px\" height=\"20\"></svg>"),
            Some((80.0, 20.0))
        );
        assert_eq!(svg_size("<svg></svg>"), None);
    }

    #[test]
    fn line_numbers_are_read_from_messages() {
        assert_eq!(line_in("parse error on line 3: unexpected"), Some(3));
        assert_eq!(line_in("no position here"), None);
    }

    #[test]
    fn the_theme_follows_the_background() {
        let theme = |bg: &str| Theme {
            id: "t".to_string(),
            foreground: "#000000".to_string(),
            background: bg.to_string(),
        };
        assert!(brightness("#101010").is_some_and(|b| b < 128.0));
        assert!(brightness("#fafafa").is_some_and(|b| b > 128.0));
        assert!(brightness("red").is_none());
        let _ = mermaid_theme(&theme("#000000"));
        let _ = mermaid_theme(&theme("nonsense"));
    }
}
