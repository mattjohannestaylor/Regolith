//! The graph's filter state, its hover preview, and the large-graph default, all headless (REQ-GRPH-1, REQ-GRPH-6,
//! REQ-GRPH-7). The window holds a [`FilterState`], turns it into the graph crate's [`Filter`] with
//! [`FilterState::to_filter`], and draws the graph that [`shown_graph`] returns. Nothing here needs GPUI.

use regolith_markdown_graph::{
    Filter, GraphData, LargeGraphNotice, apply_large_graph_default, build_graph,
};

/// What the user has chosen to show in the graph (REQ-GRPH-1). The defaults match the graph crate's
/// [`Filter::default`]: notes and the links between them, with orphans kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilterState {
    /// Keep nodes whose label contains this text, ignoring case. Empty keeps all. The window's graph filter row
    /// has a [`crate::TextBox`] for this (D95).
    pub text: String,
    /// Keep notes in this folder prefix (for example `notes/`). `None` keeps the whole vault.
    pub folder: Option<String>,
    /// Keep notes with at least one of these tags. Empty keeps all. The window's graph filter row has a
    /// [`crate::TextBox`] for the comma-separated names (D95).
    pub tags: Vec<String>,
    /// Show attachment nodes.
    pub attachments: bool,
    /// Show ghost nodes for links that match no note.
    pub unresolved: bool,
    /// Keep nodes with no edge left after filtering.
    pub orphans: bool,
}

impl Default for FilterState {
    fn default() -> Self {
        FilterState {
            text: String::new(),
            folder: None,
            tags: Vec::new(),
            attachments: false,
            unresolved: false,
            orphans: true,
        }
    }
}

impl FilterState {
    /// The defaults: the whole vault, notes only, orphans kept.
    pub fn new() -> Self {
        Self::default()
    }

    /// The graph crate's filter for this state (REQ-GRPH-1). Tag nodes are never shown here: the window has no
    /// control for them, so `show_tags` is false. Edges are not restricted by kind.
    pub fn to_filter(&self) -> Filter {
        Filter {
            text: self.text.trim().to_string(),
            path_prefix: self.folder.clone().filter(|f| !f.is_empty()),
            tags: self.tags.clone(),
            show_attachments: self.attachments,
            show_tags: false,
            show_unresolved: self.unresolved,
            show_orphans: self.orphans,
            edge_kinds: None,
        }
    }
}

/// The folder prefix that a note's folder filter keeps: the note's directory with a trailing slash (`notes/` for
/// `notes/a.md`). A note in the vault root has no folder, so the result is `None` and the folder filter is not
/// offered for it.
pub fn folder_prefix_of(note_path: &str) -> Option<String> {
    note_path.rsplit_once('/').map(|(dir, _)| format!("{dir}/"))
}

/// The graph to draw (REQ-GRPH-1, REQ-GRPH-7). `scoped` is the graph after the scope (whole vault or local) and
/// `vault_nodes` is the node count of the whole vault, which decides the large-graph default. The filter is
/// applied after that default, so a user who turned a kind on keeps it below the threshold only.
pub fn shown_graph(
    scoped: &GraphData,
    vault_nodes: usize,
    filter: &FilterState,
    threshold: usize,
) -> (GraphData, Option<LargeGraphNotice>) {
    let (effective, notice) =
        apply_large_graph_default(&filter.to_filter(), vault_nodes, threshold);
    let shown = build_graph(scoped.clone()).filtered(&effective);
    (shown, notice)
}

/// A bounded excerpt of a note for the hover preview (REQ-GRPH-6). The leading frontmatter block (a `---` line,
/// lines, and a closing `---` line) is skipped. Then up to `max_lines` non-empty lines are kept, and the result is
/// cut to `max_chars` characters with `…` when it is longer. Cuts land on character boundaries, so multi-byte text
/// is never split.
pub fn preview_excerpt(note: &str, max_lines: usize, max_chars: usize) -> String {
    let body = skip_frontmatter(note);
    let mut lines: Vec<&str> = Vec::new();
    for line in body.lines() {
        if lines.len() >= max_lines {
            break;
        }
        let line = line.trim_end();
        if !line.trim().is_empty() {
            lines.push(line);
        }
    }
    let joined = lines.join("\n");
    if joined.chars().count() <= max_chars {
        return joined;
    }
    let mut cut: String = joined.chars().take(max_chars.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

fn skip_frontmatter(note: &str) -> &str {
    let mut lines = note.split_inclusive('\n');
    let Some(first) = lines.next() else {
        return note;
    };
    if first.trim_end() != "---" {
        return note;
    }
    let mut offset = first.len();
    for line in lines {
        offset += line.len();
        if line.trim_end() == "---" {
            return &note[offset..];
        }
    }
    // No closing line: the block is not frontmatter, so the note is shown as written.
    note
}

#[cfg(test)]
mod tests {
    use super::*;
    use regolith_markdown_graph::{Edge, EdgeKind, LARGE_GRAPH_NODES, Node, NodeKind};

    fn node(id: &str, kind: NodeKind) -> Node {
        Node {
            id: id.to_string(),
            kind,
            label: id.to_string(),
            tags: Vec::new(),
        }
    }

    #[test]
    fn the_default_state_is_the_default_filter_of_the_graph_crate() {
        assert_eq!(FilterState::new().to_filter(), Filter::default());
    }

    #[test]
    fn each_control_maps_to_its_filter_field() {
        let state = FilterState {
            text: "  plan ".to_string(),
            folder: Some("notes/".to_string()),
            tags: vec!["work".to_string()],
            attachments: true,
            unresolved: true,
            orphans: false,
        };
        let f = state.to_filter();
        assert_eq!(f.text, "plan");
        assert_eq!(f.path_prefix.as_deref(), Some("notes/"));
        assert_eq!(f.tags, vec!["work".to_string()]);
        assert!(f.show_attachments && f.show_unresolved && !f.show_orphans);
        assert!(!f.show_tags, "the window has no tag-node control");
        assert_eq!(f.edge_kinds, None);
    }

    #[test]
    fn an_empty_folder_keeps_the_whole_vault() {
        let state = FilterState {
            folder: Some(String::new()),
            ..FilterState::new()
        };
        assert_eq!(state.to_filter().path_prefix, None);
    }

    #[test]
    fn the_folder_prefix_is_the_notes_directory_and_root_notes_have_none() {
        assert_eq!(folder_prefix_of("notes/a.md").as_deref(), Some("notes/"));
        assert_eq!(
            folder_prefix_of("deep/er/b.md").as_deref(),
            Some("deep/er/")
        );
        assert_eq!(folder_prefix_of("root.md"), None);
    }

    #[test]
    fn the_preview_skips_frontmatter_and_blank_lines() {
        let note = "---\ntitle: x\ntags: [a]\n---\n\n# Plan\n\nFirst line.\nSecond line.\n";
        assert_eq!(
            preview_excerpt(note, 10, 500),
            "# Plan\nFirst line.\nSecond line."
        );
    }

    #[test]
    fn the_preview_is_bounded_by_lines_and_by_characters() {
        let note = "a\nb\nc\nd\n";
        assert_eq!(preview_excerpt(note, 2, 500), "a\nb", "two lines at most");
        let long = "x".repeat(50);
        let cut = preview_excerpt(&long, 4, 10);
        assert_eq!(cut.chars().count(), 10);
        assert!(cut.ends_with('…'));
    }

    #[test]
    fn the_preview_never_splits_a_multi_byte_character() {
        let note = "héllo wörld ünïcode 漢字 テキスト";
        let cut = preview_excerpt(note, 1, 8);
        assert_eq!(cut.chars().count(), 8);
        assert!(cut.ends_with('…'));
    }

    #[test]
    fn a_file_that_opens_like_frontmatter_but_never_closes_is_shown_as_written() {
        let note = "---\nno closing line\n";
        assert_eq!(preview_excerpt(note, 5, 500), "---\nno closing line");
    }

    #[test]
    fn shown_graph_keeps_notes_by_default_and_hides_the_rest() {
        let data = GraphData {
            nodes: vec![
                node("a.md", NodeKind::Note),
                node("b.md", NodeKind::Note),
                node("ghost", NodeKind::Ghost),
                node("pic.png", NodeKind::Attachment),
            ],
            edges: vec![Edge {
                from: "a.md".to_string(),
                to: "ghost".to_string(),
                kind: EdgeKind::Wikilink,
            }],
        };
        let (shown, notice) = shown_graph(&data, 4, &FilterState::new(), LARGE_GRAPH_NODES);
        let ids: Vec<&str> = shown.nodes.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["a.md", "b.md"],
            "notes only, as the default view always was"
        );
        assert!(
            shown.edges.is_empty(),
            "the edge to the hidden ghost goes with it"
        );
        assert!(notice.is_none(), "a small graph gets no large-graph notice");
    }
}
