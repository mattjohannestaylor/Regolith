//! The registry of block kinds (6.18.2, REQ-BLK-1, REQ-BLK-5, D64) and block discovery.
//!
//! Whether a fenced code block is a *block* is decided here and nowhere else: `editor-core`
//! (decorations) and `blocks` (drawing) both ask this module, so the two cannot disagree. The
//! registry is closed: built-in kinds only. Recognizing a block never changes the note's bytes.

use crate::contract::{Attrs, ByteRange, NodeId, NodeKind, SyntaxSnapshot};

/// Every registered block kind, in the order of the table in 6.18.2.
pub const BLOCK_KINDS: [&str; 6] = [
    "mermaid", "rg-svg", "rg-html", "rg-chart", "rg-query", "base",
];

/// The prefix of the kinds that belong to Regolith (D64).
pub const BLOCK_PREFIX: &str = "rg-";

/// The registered kind named by the first word of a fence's info string, or `None` (REQ-BLK-1).
///
/// The comparison ignores ASCII case, as the editor does for `mermaid`. `html`, `svg`, `query`,
/// `dataview` and unknown `rg-*` words are not registered.
pub fn block_kind(info: &str) -> Option<&'static str> {
    let word = info.split_whitespace().next()?;
    BLOCK_KINDS
        .iter()
        .copied()
        .find(|k| k.eq_ignore_ascii_case(word))
}

/// A recognized info string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockInfo {
    /// The registered kind.
    pub kind: &'static str,
    /// Words followed the kind. They are ignored and flagged (6.18.2).
    pub extra_words: bool,
}

/// Recognize an info string, noting extra words after the kind.
pub fn block_info(info: &str) -> Option<BlockInfo> {
    let kind = block_kind(info)?;
    Some(BlockInfo {
        kind,
        extra_words: info.split_whitespace().nth(1).is_some(),
    })
}

/// An `rg-*` word that is not a registered kind: drawn as code with an "unknown block" badge and
/// never run (6.18.2).
pub fn is_unknown_rg_kind(info: &str) -> bool {
    match info.split_whitespace().next() {
        Some(word) => {
            word.len() >= BLOCK_PREFIX.len()
                && word.is_char_boundary(BLOCK_PREFIX.len())
                && word[..BLOCK_PREFIX.len()].eq_ignore_ascii_case(BLOCK_PREFIX)
                && block_kind(word).is_none()
        }
        None => false,
    }
}

/// The info string of a fence opener line: what follows the run of backticks or tildes, trimmed.
/// `None` when the line is not a fence opener.
pub fn fence_info(opener: &str) -> Option<&str> {
    let t = opener.trim_start();
    let c = t.chars().next()?;
    if c != '`' && c != '~' {
        return None;
    }
    let run = t.chars().take_while(|&x| x == c).count();
    if run < 3 {
        return None;
    }
    Some(t[run..].trim())
}

/// A block found in a note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundBlock {
    /// The syntax node of the fence.
    pub node: NodeId,
    /// The registered kind.
    pub kind: &'static str,
    /// The whole fence, markers included (what the editor replaces while no endpoint is inside).
    pub range: ByteRange,
    /// The bytes between the fences, as in the note.
    pub content_range: ByteRange,
    /// Words after the kind in the info string.
    pub extra_words: bool,
    /// Whether the closing fence is present. An unclosed fence still draws what it has.
    pub closed: bool,
}

/// Find every block of the snapshot's text, in document order, at any container depth.
/// Other fences, including unknown `rg-*` kinds, are not returned (REQ-BLK-1). Reads only.
pub fn find_blocks(text: &str, snapshot: &dyn SyntaxSnapshot) -> Vec<FoundBlock> {
    let mut out = Vec::new();
    for i in 0..snapshot.node_count() {
        let node = snapshot.node(NodeId(i as u32));
        if node.kind != NodeKind::CodeBlock {
            continue;
        }
        if !matches!(node.attrs, Attrs::CodeBlock { fenced: true, .. }) {
            continue;
        }
        let Some(open) = node.open_markers.first() else {
            continue;
        };
        let Some(opener) = text.get(open.clone()) else {
            continue;
        };
        let Some(info) = fence_info(opener) else {
            continue;
        };
        let Some(found) = block_info(info) else {
            continue;
        };
        out.push(FoundBlock {
            node: node.id,
            kind: found.kind,
            range: node.range.clone(),
            content_range: node.content_range.clone(),
            extra_words: found.extra_words,
            closed: !node.close_markers.is_empty(),
        });
    }
    out.sort_by_key(|b| b.range.start);
    out
}

/// The source of a block: the bytes between the fences with the container prefix of the opening
/// line (`> `, indentation) removed from each line, line breaks kept. The note is not changed.
///
/// `fence_line_start` is the offset where the opening fence's line starts; the text between it and
/// the fence is the container prefix.
pub fn block_source(text: &str, block: &FoundBlock, fence_line_start: usize) -> String {
    let body = text.get(block.content_range.clone()).unwrap_or("");
    let prefix = text.get(fence_line_start..block.range.start).unwrap_or("");
    if prefix.is_empty() {
        return body.to_string();
    }
    let quote_only = prefix.chars().all(|c| c == '>' || c == ' ');
    let mut out = String::with_capacity(body.len());
    for line in body.split_inclusive('\n') {
        if let Some(rest) = line.strip_prefix(prefix) {
            out.push_str(rest);
        } else if quote_only {
            let mut rest = line;
            while let Some(r) = rest.strip_prefix('>') {
                rest = r.strip_prefix(' ').unwrap_or(r);
            }
            out.push_str(rest);
        } else {
            out.push_str(line);
        }
    }
    out
}

/// The offset where the line containing `offset` starts.
pub fn line_start(text: &str, offset: usize) -> usize {
    let end = offset.min(text.len());
    text.as_bytes()[..end]
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_registered_kinds_are_blocks() {
        for k in BLOCK_KINDS {
            assert_eq!(block_kind(k), Some(k));
        }
        assert_eq!(block_kind("rg-chart"), Some("rg-chart"));
        assert_eq!(block_kind("RG-Query"), Some("rg-query"));
        assert_eq!(block_kind("Mermaid"), Some("mermaid"));
        for not in [
            "html",
            "svg",
            "query",
            "dataview",
            "tasks",
            "rg-unknown",
            "rg-",
            "",
            "rg-chartx",
            "chart",
        ] {
            assert_eq!(block_kind(not), None, "{not:?}");
        }
    }

    #[test]
    fn extra_words_are_flagged_and_unknown_rg_kinds_are_named() {
        assert_eq!(
            block_info("rg-chart"),
            Some(BlockInfo {
                kind: "rg-chart",
                extra_words: false
            })
        );
        assert_eq!(
            block_info("rg-chart wide"),
            Some(BlockInfo {
                kind: "rg-chart",
                extra_words: true
            })
        );
        assert_eq!(block_info("python"), None);
        assert!(is_unknown_rg_kind("rg-widget"));
        assert!(is_unknown_rg_kind("RG-X extra"));
        assert!(!is_unknown_rg_kind("rg-chart"));
        assert!(!is_unknown_rg_kind("html"));
        assert!(!is_unknown_rg_kind("é"));
    }

    #[test]
    fn fence_info_reads_the_text_after_the_fence_run() {
        assert_eq!(fence_info("```rg-chart"), Some("rg-chart"));
        assert_eq!(fence_info("~~~~ rg-query  "), Some("rg-query"));
        assert_eq!(fence_info("  ```mermaid"), Some("mermaid"));
        assert_eq!(fence_info("``"), None);
        assert_eq!(fence_info("text"), None);
    }

    #[test]
    fn the_container_prefix_is_removed_from_each_line() {
        let text = "> ```rg-chart\n> type: bar\n> title: T\n> ```\n";
        let block = FoundBlock {
            node: NodeId(0),
            kind: "rg-chart",
            range: 2..text.len() - 1,
            content_range: 14..text.len() - 6,
            extra_words: false,
            closed: true,
        };
        assert_eq!(block_source(text, &block, 0), "type: bar\ntitle: T\n");
    }

    #[test]
    fn line_start_finds_the_start_of_the_line() {
        assert_eq!(line_start("ab\ncd", 4), 3);
        assert_eq!(line_start("ab\ncd", 1), 0);
        assert_eq!(line_start("", 5), 0);
    }
}
