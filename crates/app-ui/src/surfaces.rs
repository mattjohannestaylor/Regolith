//! The vault-wide lists behind the Tasks, Bases and Graph surfaces (D260, SURF-3/4/5), computed from a session.
//!
//! Notes in the session's resolved template folder (`Session::is_template_path`) are left out of all three: a
//! template's unchecked tasks, placeholder fields and links are not the vault's. The window draws these lists;
//! keeping them here, over `&dyn Session`, lets the acceptance tests check the exclusion on a real session.

use regolith_markdown_index::{NoteInfo, PropertyRow};
use regolith_markdown_tasks::{IndexedTask, tasks_from_rows};
use regolith_markdown_vault_core::VaultPath;
use regolith_markdown_workspace::Session;

use crate::graphview::{LinkTo, NoteEntry};

fn is_template(session: &dyn Session, path: &str) -> bool {
    VaultPath::new(path).is_ok_and(|p| session.is_template_path(&p))
}

/// Every task of the vault from the index, in index order, without the template folder's.
pub fn vault_tasks(session: &dyn Session) -> Vec<IndexedTask> {
    tasks_from_rows(&session.index().tasks())
        .into_iter()
        .filter(|t| !is_template(session, &t.path))
        .collect()
}

/// Every note of the vault with its typed frontmatter properties, without the template folder's notes.
pub fn base_notes(session: &dyn Session) -> Vec<(NoteInfo, Vec<PropertyRow>)> {
    let index = session.index();
    index
        .notes()
        .into_iter()
        .filter(|n| !is_template(session, &n.path))
        .map(|n| {
            let props = index.properties(&n.path);
            (n, props)
        })
        .collect()
}

/// The graph's notes: every note but the template folder's, each with its links (a link into the template
/// folder is dropped too, so no template node comes back as a link target).
pub(crate) fn graph_entries(session: &dyn Session) -> Vec<NoteEntry> {
    let index = session.index();
    index
        .notes()
        .into_iter()
        .filter(|n| !is_template(session, &n.path))
        .map(|info| {
            let links = index
                .links_from(&info.path)
                .into_iter()
                .filter(|row| {
                    !row.target
                        .as_deref()
                        .is_some_and(|t| is_template(session, t))
                })
                .map(|row| LinkTo {
                    target: row.target,
                    target_text: row.target_text,
                    kind: row.kind,
                })
                .collect();
            NoteEntry {
                path: info.path,
                title: info.title,
                tags: info.tags,
                links,
            }
        })
        .collect()
}

/// The ids of the graph's nodes (note paths, attachment paths and ghost labels), sorted: what the graph view
/// would draw, before its own filters.
pub fn graph_node_ids(session: &dyn Session) -> Vec<String> {
    let mut ids: Vec<String> = crate::graphview::graph_from_notes(&graph_entries(session))
        .nodes
        .into_iter()
        .map(|n| n.id)
        .collect();
    ids.sort();
    ids
}
