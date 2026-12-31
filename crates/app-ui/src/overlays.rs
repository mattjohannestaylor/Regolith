//! The pure rows and navigation of the window's text-box overlays (D121, REQ-SRCH-6, REQ-SRCH-10,
//! REQ-CMD-2, REQ-CMD-3). The window owns the GPUI entities and calls these functions to turn index
//! and registry results into a list, and to walk that list with Up and Down. Nothing here draws.

use std::ops::Range;

use regolith_markdown_app_model::PaletteItem;
use regolith_markdown_index::{SearchHit, SwitchHit};

/// One row of any overlay. Everything the window needs to act on a choice is kept with the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverlayRow {
    /// A full-text search hit: the note and the exact place to jump to (REQ-SRCH-6).
    Search {
        path: String,
        snippet: String,
        /// Where the words that matched are in `snippet`, in bytes.
        marks: Vec<Range<usize>>,
        range: Range<usize>,
    },
    /// A quick-switcher hit (REQ-SRCH-10).
    Switch { path: String },
    /// A command in the palette (REQ-CMD-2).
    Command {
        id: String,
        label: String,
        shortcut: Option<String>,
    },
    /// A vault file offered by an "Open…" picker (MENU-2 item 1).
    File { path: String },
}

impl OverlayRow {
    /// The text shown in the row.
    pub fn label(&self) -> &str {
        match self {
            OverlayRow::Search { path, snippet, .. } if snippet.is_empty() => path,
            OverlayRow::Search { snippet, .. } => snippet,
            OverlayRow::Switch { path } => path,
            OverlayRow::Command { label, .. } => label,
            OverlayRow::File { path } => path,
        }
    }

    /// A second line, for a search hit's note.
    pub fn detail(&self) -> Option<&str> {
        match self {
            OverlayRow::Search { path, .. } => Some(path),
            _ => None,
        }
    }
}

/// The vault files an "Open…" picker lists (MENU-2 item 1, owner option A1): those whose extension
/// is one of `extension` (no dot, case-insensitive; comma-separated when a kind has a compatibility
/// extension, such as `mermaid,mmd`), whose path contains `query` when that is not empty, sorted by
/// path. The tree already holds this list; this only filters it.
pub fn files_with_extension(files: &[String], extension: &str, query: &str) -> Vec<String> {
    let needles: Vec<String> = extension
        .split(',')
        .filter(|part| !part.is_empty())
        .map(|part| format!(".{}", part.trim().to_ascii_lowercase()))
        .collect();
    files_matching(files, query, |path| {
        let lower = path.to_ascii_lowercase();
        needles.iter().any(|needle| lower.ends_with(needle))
    })
}

/// Every vault file a file-card picker lists (C4, ticket §7, owner ruling 5): no extension
/// filter at all — the document model holds any vault-relative path and the tree's dispatch
/// opens every kind — whose path contains `query` when that is not empty, sorted by path. The
/// same query rule as [`files_with_extension`], so the two pickers type alike; only the
/// extension predicate differs, and the single-extension callers are untouched.
pub fn all_files(files: &[String], query: &str) -> Vec<String> {
    files_matching(files, query, |_| true)
}

/// The shared picker filter: `keep` decides the kind, `query` a case-insensitive substring of
/// the path, and the result is sorted by path, as both pickers have always listed.
fn files_matching(files: &[String], query: &str, keep: impl Fn(&str) -> bool) -> Vec<String> {
    let query = query.trim().to_ascii_lowercase();
    let mut out: Vec<String> = files
        .iter()
        .filter(|path| keep(path))
        .filter(|path| query.is_empty() || path.to_ascii_lowercase().contains(&query))
        .cloned()
        .collect();
    out.sort();
    out
}

/// The first snippet of each hit, in result order (REQ-SRCH-6). Hits with no snippet still get a row,
/// so a match in a title or a tag can be opened.
pub fn search_rows(hits: &[SearchHit]) -> Vec<OverlayRow> {
    hits.iter()
        .map(|hit| {
            let Some(s) = hit.snippets.first() else {
                return OverlayRow::Search {
                    path: hit.path.clone(),
                    snippet: String::new(),
                    marks: Vec::new(),
                    range: 0..0,
                };
            };
            // The line's heading, list or quote marker says nothing about the match.
            let text = s
                .text
                .trim_start_matches(|c: char| c.is_whitespace() || "#>-*+".contains(c));
            let cut = s.text.len() - text.len();
            OverlayRow::Search {
                path: hit.path.clone(),
                snippet: text.to_string(),
                marks: s
                    .highlights
                    .iter()
                    .filter(|r| r.start >= cut && r.end > r.start)
                    .map(|r| r.start - cut..r.end - cut)
                    .filter(|r| text.get(r.clone()).is_some())
                    .collect(),
                range: s.range.clone(),
            }
        })
        .collect()
}

/// The quick-switcher's hits, in its own order (REQ-SRCH-10).
pub fn switch_rows(hits: &[SwitchHit]) -> Vec<OverlayRow> {
    hits.iter()
        .map(|hit| OverlayRow::Switch {
            path: hit.path.clone(),
        })
        .collect()
}

/// The palette, in registry order (REQ-CMD-2).
pub fn command_rows(items: &[PaletteItem]) -> Vec<OverlayRow> {
    items
        .iter()
        .map(|item| OverlayRow::Command {
            id: item.id.clone(),
            label: item.label.clone(),
            shortcut: item.shortcut.clone(),
        })
        .collect()
}

/// Move a selected row by `delta`, stopping at the ends (Up and Down in a text box, D121). An empty
/// list stays at 0.
pub fn move_selection(selected: usize, delta: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let max = len - 1;
    let next = selected as isize + delta;
    next.clamp(0, max as isize) as usize
}

/// A row's two lines for a note (D258): the note's title (its file name without `.md`) and its
/// folder, `""` at the vault root.
pub fn title_and_folder(path: &str) -> (String, String) {
    let (folder, file) = path.rsplit_once('/').unwrap_or(("", path));
    let title = file.strip_suffix(".md").unwrap_or(file);
    (title.to_string(), folder.to_string())
}

/// Which characters of `text` a fuzzy `query` matched (D258): each query character in order,
/// case-insensitively, the earliest it can be. Character indices; empty when it does not match.
pub fn fuzzy_positions(text: &str, query: &str) -> Vec<usize> {
    let wanted: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    let mut positions = Vec::new();
    let mut next = 0;
    for (i, c) in text.chars().enumerate() {
        if next < wanted.len() && c.to_lowercase().eq(std::iter::once(wanted[next])) {
            positions.push(i);
            next += 1;
        }
    }
    if next == wanted.len() {
        positions
    } else {
        Vec::new()
    }
}

/// How well a command's label answers what was typed, best first: it begins with it, a word in it
/// does, it contains it, its letters occur in order. `None` when it does not match.
pub fn command_rank(label: &str, query: &str) -> Option<u8> {
    let (label, query) = (label.to_lowercase(), query.trim().to_lowercase());
    if query.is_empty() || label.starts_with(&query) {
        return Some(0);
    }
    if label.contains(&format!(" {query}")) {
        return Some(1);
    }
    if label.contains(&query) {
        return Some(2);
    }
    (!fuzzy_positions(&label, &query).is_empty()).then_some(3)
}

/// `text` cut into runs, each marked or not. Marks that overlap or run backwards are skipped.
pub fn marked_runs(text: &str, marks: &[Range<usize>]) -> Vec<(String, bool)> {
    let mut runs = Vec::new();
    let mut at = 0;
    for mark in marks {
        let (Some(before), Some(marked)) = (text.get(at..mark.start), text.get(mark.clone()))
        else {
            continue;
        };
        if !before.is_empty() {
            runs.push((before.to_string(), false));
        }
        runs.push((marked.to_string(), true));
        at = mark.end;
    }
    if at < text.len() {
        runs.push((text[at..].to_string(), false));
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snippet_is_cut_where_it_matched() {
        let runs = marked_runs("a café here", &[2..7, 3..4]);
        assert_eq!(
            runs,
            [
                ("a ".to_string(), false),
                ("café".to_string(), true),
                (" here".to_string(), false)
            ]
        );
        assert_eq!(marked_runs("", &[]), []);
    }

    #[test]
    fn the_command_that_begins_with_the_query_comes_first() {
        let rank = |label: &str| command_rank(label, "ne");
        assert_eq!(rank("New note"), Some(0));
        assert_eq!(rank("Find next"), Some(1));
        assert_eq!(rank("Settings"), None);
        assert_eq!(rank("Insert line"), Some(2));
        assert_eq!(rank("Navigate"), Some(3));
        assert_eq!(command_rank("Anything", " "), Some(0));
    }

    #[test]
    fn a_search_row_keeps_where_the_jump_lands() {
        let highlight = 2..10;
        let hits = vec![SearchHit {
            path: "notes/a.md".to_string(),
            score: 1.0,
            snippets: vec![regolith_markdown_index::Snippet {
                text: "a matching line".to_string(),
                highlights: vec![highlight],
                line: 4,
                range: 120..128,
            }],
            fields: Vec::new(),
            fuzzy: false,
        }];
        let rows = search_rows(&hits);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].label(), "a matching line");
        assert_eq!(rows[0].detail(), Some("notes/a.md"));
        assert_eq!(
            rows[0],
            OverlayRow::Search {
                path: "notes/a.md".to_string(),
                snippet: "a matching line".to_string(),
                marks: std::iter::once(2..10).collect(),
                range: 120..128,
            }
        );
    }

    #[test]
    fn a_hit_without_a_snippet_still_has_a_row() {
        let hits = vec![SearchHit {
            path: "notes/only-title.md".to_string(),
            score: 1.0,
            snippets: Vec::new(),
            fields: Vec::new(),
            fuzzy: false,
        }];
        assert_eq!(search_rows(&hits)[0].label(), "notes/only-title.md");
    }

    #[test]
    fn up_and_down_stop_at_the_ends() {
        assert_eq!(move_selection(0, -1, 3), 0);
        assert_eq!(move_selection(0, 1, 3), 1);
        assert_eq!(move_selection(2, 1, 3), 2);
        assert_eq!(move_selection(5, 1, 0), 0);
    }

    #[test]
    fn d258_rows_split_title_and_folder_and_mark_matches() {
        assert_eq!(
            title_and_folder("notes/Meeting notes.md"),
            ("Meeting notes".to_string(), "notes".to_string())
        );
        assert_eq!(
            title_and_folder("Welcome.md"),
            ("Welcome".to_string(), String::new())
        );
        assert_eq!(fuzzy_positions("Meeting notes", "meet"), vec![0, 1, 2, 3]);
        assert_eq!(fuzzy_positions("Meeting notes", "mtn"), vec![0, 3, 5]);
        assert!(fuzzy_positions("Welcome", "xyz").is_empty());
        assert!(fuzzy_positions("Welcome", "").is_empty());
    }

    /// MENU-2 item 1: the picker lists only its own extension, filters by a case-insensitive
    /// substring, and sorts by path. A `.pdf.bak` is not a PDF.
    #[test]
    fn a_file_picker_lists_one_kind_by_name() {
        let files: Vec<String> = [
            "b.PDF",
            "a.pdf",
            "notes/c.pdf",
            "img.png",
            "a.DRAWIO",
            "x.pdf.bak",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            files_with_extension(&files, "pdf", ""),
            vec!["a.pdf", "b.PDF", "notes/c.pdf"]
        );
        assert_eq!(
            files_with_extension(&files, "pdf", "NOTES"),
            vec!["notes/c.pdf"]
        );
        assert_eq!(files_with_extension(&files, "drawio", ""), vec!["a.DRAWIO"]);
        assert!(files_with_extension(&files, "excalidraw", "").is_empty());

        // A kind with a compatibility extension lists both, case-insensitively, and still
        // ignores near-misses. New Mermaid files use `.mermaid`; existing `.mmd` files stay listed.
        let diagrams: Vec<String> = [
            "notes/flow.mermaid",
            "notes/legacy.mmd",
            "notes/LEGACY.MMD",
            "notes/flow.mermaid.bak",
            "notes/drawio.drawio",
            "notes/plain.md",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            files_with_extension(&diagrams, "mermaid,mmd", ""),
            vec!["notes/LEGACY.MMD", "notes/flow.mermaid", "notes/legacy.mmd"]
        );
        assert_eq!(
            files_with_extension(&diagrams, "mermaid,mmd", "LEGACY"),
            vec!["notes/LEGACY.MMD", "notes/legacy.mmd"]
        );
    }

    /// C4 (ticket §7, owner ruling 5): the file-card picker lists every vault file — notes,
    /// boards, images and anything else, duplicates in the vault list included — filtered only
    /// by the typed substring, sorted. The single-extension picker above is unchanged.
    #[test]
    fn a_card_picker_lists_every_vault_file_by_name() {
        let files: Vec<String> = [
            "img.png",
            "notes/welcome.md",
            "Board.canvas",
            "x.pdf.bak",
            "docs/a.pdf",
            "notes/welcome.md", // a duplicate the vault list may hold twice: kept, not deduped
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            all_files(&files, ""),
            vec![
                "Board.canvas",
                "docs/a.pdf",
                "img.png",
                "notes/welcome.md",
                "notes/welcome.md",
                "x.pdf.bak",
            ]
        );
        assert_eq!(
            all_files(&files, "WELCOME"),
            vec!["notes/welcome.md", "notes/welcome.md"],
            "the query is case-insensitive, as the other picker's is"
        );
        assert_eq!(all_files(&files, "canvas"), vec!["Board.canvas"]);
        assert!(all_files(&files, "no-such-file").is_empty());
        // The extension picker still refuses every other kind.
        assert_eq!(files_with_extension(&files, "pdf", ""), vec!["docs/a.pdf"]);
    }
}
