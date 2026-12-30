//! Inline diagram fences: the link between a diagram card in a Markdown note and its native editor.
//!
//! A diagram inserted into a note is a fenced block. Double-clicking its card opens the matching
//! Mermaid, Excalidraw or draw.io tab bound to that fence through an [`InlineDiagramTarget`]; the
//! fence finder here locates and replaces the fenced source without touching the surrounding note.
//!
//! Licence: AGPL-3.0-or-later (D102, D369).

use std::ops::Range;

/// The note fence a native diagram tab edits when it was opened from a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineDiagramTarget {
    /// Vault path of the Markdown note that holds the fence.
    pub note_path: String,
    /// Fence info string: `mermaid`, `excalidraw` or `drawio`.
    pub kind: String,
    /// The fence body source as it was last read from or written to the note.
    pub fence_source: String,
}

impl InlineDiagramTarget {
    /// Bind a diagram editor tab to the fence in `note_path`.
    pub fn new(
        note_path: impl Into<String>,
        kind: impl Into<String>,
        source: impl Into<String>,
    ) -> Self {
        Self {
            note_path: note_path.into(),
            kind: kind.into(),
            fence_source: source.into(),
        }
    }

    /// Whether two targets identify the same fence (the note, kind and original source).
    pub fn same_fence(&self, other: &Self) -> bool {
        self.note_path == other.note_path
            && self.kind == other.kind
            && self.fence_source == other.fence_source
    }
}

/// The kind of a diagram card that can open a native editor on double-click.
pub fn editable_kind(kind: &str) -> bool {
    matches!(kind, "mermaid" | "excalidraw" | "drawio")
}

/// One line with its byte span in the whole text, excluding its line ending.
fn lines_with_offsets(text: &str) -> Vec<(usize, usize, &str)> {
    let mut out = Vec::new();
    let mut start = 0usize;
    for part in text.split_inclusive('\n') {
        let body = part.strip_suffix('\n').unwrap_or(part);
        let body = body.strip_suffix('\r').unwrap_or(body);
        out.push((start, start + body.len(), body));
        start += part.len();
    }
    if out.is_empty() || start < text.len() {
        // `split_inclusive` always yields the final partial line, so this is only defensive.
        let body = &text[start..];
        out.push((start, text.len(), body));
    }
    out
}

/// The fence marker run, its length and the info text after it, or `None` when `line` is not a
/// fence opener. This mirrors the editor engine's `view_fences` scan so the finder edits exactly
/// the fence whose card was double-clicked.
fn fence_marker(line: &str) -> Option<(char, usize, &str)> {
    let trimmed = line.trim_start();
    let marker = trimmed.chars().next().filter(|&c| matches!(c, '`' | '~'))?;
    let len = trimmed.chars().take_while(|&c| c == marker).count();
    if len < 3 {
        return None;
    }
    let rest = &trimmed[len..];
    if marker == '`' && rest.contains('`') {
        return None;
    }
    Some((marker, len, rest))
}

/// Text with CRLF line endings folded to LF, to compare a note's fence body with the editor's
/// line-ending-normalized card source.
fn with_lf_endings(text: &str) -> String {
    if text.contains("\r\n") {
        text.replace("\r\n", "\n")
    } else {
        text.to_string()
    }
}

/// The note's dominant line ending: CRLF only when it is strictly more common, like the editor's
/// `CrMap::dominant_newline`.
fn dominant_newline(text: &str) -> &'static str {
    let bytes = text.as_bytes();
    let mut crlf = 0usize;
    let mut bare_lf = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
            crlf += 1;
            i += 2;
            continue;
        }
        if bytes[i] == b'\n' {
            bare_lf += 1;
        }
        i += 1;
    }
    if crlf > bare_lf { "\r\n" } else { "\n" }
}

/// A fence's body byte range: from the start of the line after its opening fence to the start of
/// its closing fence line. `None` when no closed fence of `kind` has the body source `source`.
pub fn fence_body_range(text: &str, kind: &str, source: &str) -> Option<Range<usize>> {
    let lines = lines_with_offsets(text);
    let mut open: Option<(char, usize, usize, bool)> = None;
    for (i, line) in lines.iter().enumerate() {
        let Some((marker, len, rest)) = fence_marker(line.2) else {
            continue;
        };
        match open {
            None => {
                open = Some((marker, len, i, rest.trim() == kind));
            }
            Some((open_marker, open_len, open_line, target)) => {
                if open_marker == marker && len >= open_len && rest.trim().is_empty() {
                    if target {
                        let body_start = lines.get(open_line + 1).map_or(text.len(), |line| line.0);
                        let body_end = line.0;
                        if body_start <= body_end {
                            let body = &text[body_start..body_end];
                            let core = if let Some(stripped) = body.strip_suffix("\r\n") {
                                stripped
                            } else if let Some(stripped) = body.strip_suffix('\n') {
                                stripped
                            } else {
                                body
                            };
                            if with_lf_endings(core) == with_lf_endings(source) {
                                return Some(body_start..body_end);
                            }
                        }
                    }
                    open = None;
                }
            }
        }
    }
    None
}

/// Replace the body of the fence matching `old_source` with `new_source`, preserving the fence
/// markers and line ending. Returns the byte range in `text` to replace and the replacement.
pub fn replace_fence_source(
    text: &str,
    kind: &str,
    old_source: &str,
    new_source: &str,
) -> Option<(Range<usize>, String)> {
    let range = fence_body_range(text, kind, old_source)?;
    let body = &text[range.clone()];
    let ending = if body.ends_with("\r\n") {
        "\r\n"
    } else if body.ends_with('\n') {
        "\n"
    } else {
        dominant_newline(text)
    };
    let lf = new_source.replace("\r\n", "\n");
    let converted = if ending == "\r\n" {
        lf.replace('\n', "\r\n")
    } else {
        lf
    };
    let replacement = if converted.is_empty() && range.is_empty() {
        String::new()
    } else {
        format!("{converted}{ending}")
    };
    Some((range, replacement))
}
