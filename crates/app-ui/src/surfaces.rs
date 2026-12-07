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

/// The Bases surface as a table (D260, SURF-4): a `Note` column, then one column per frontmatter key that at least one
/// row has, in alphabetical order. A row without a key has an empty cell.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BasesTable {
    /// The property columns, after `Note`.
    pub columns: Vec<String>,
    /// The rows.
    pub rows: Vec<BasesRow>,
}

/// One note of the Bases table.
#[derive(Clone, Debug, PartialEq)]
pub struct BasesRow {
    /// The note's vault path.
    pub path: String,
    /// Its title.
    pub title: String,
    /// One cell per column of [`BasesTable::columns`]; empty when the note has no such key.
    pub cells: Vec<String>,
}

fn value_text(value: &regolith_markdown_syntax::PropertyValue) -> String {
    use regolith_markdown_syntax::PropertyValue as V;
    match value {
        V::Text(s) | V::Date(s) | V::DateTime(s) | V::Other(s) => s.clone(),
        V::List(items) => items.join(", "),
        V::Number(n) => n.to_string(),
        V::Checkbox(b) => b.to_string(),
    }
}

/// The table for `notes` (from [`base_notes`]), rows in the order given.
pub fn bases_table(notes: &[(NoteInfo, Vec<PropertyRow>)]) -> BasesTable {
    let mut columns: Vec<String> = notes
        .iter()
        .flat_map(|(_, props)| props.iter().map(|p| p.key.clone()))
        .collect();
    columns.sort();
    columns.dedup();
    let rows = notes
        .iter()
        .map(|(note, props)| BasesRow {
            path: note.path.clone(),
            title: note.title.clone(),
            cells: columns
                .iter()
                .map(|c| {
                    props
                        .iter()
                        .find(|p| &p.key == c)
                        .map(|p| value_text(&p.value))
                        .unwrap_or_default()
                })
                .collect(),
        })
        .collect();
    BasesTable { columns, rows }
}

/// Sort the rows by a column: `None` is the `Note` column, `Some(i)` a property column. Text compares without case;
/// empty cells go last either way.
pub fn sort_bases(table: &mut BasesTable, column: Option<usize>, ascending: bool) {
    let key = |r: &BasesRow| -> String {
        match column {
            None => r.title.to_lowercase(),
            Some(i) => r.cells.get(i).map(|c| c.to_lowercase()).unwrap_or_default(),
        }
    };
    table.rows.sort_by(|a, b| {
        let (ka, kb) = (key(a), key(b));
        match (ka.is_empty(), kb.is_empty()) {
            (true, false) => std::cmp::Ordering::Greater,
            (false, true) => std::cmp::Ordering::Less,
            _ if ascending => ka.cmp(&kb),
            _ => kb.cmp(&ka),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use regolith_markdown_syntax::PropertyValue;

    fn note(path: &str, props: &[(&str, &str)]) -> (NoteInfo, Vec<PropertyRow>) {
        let info = NoteInfo {
            path: path.to_string(),
            size: 0,
            mtime_ns: 0,
            title: path.trim_end_matches(".md").to_string(),
            aliases: Vec::new(),
            tags: Vec::new(),
            words: 0,
        };
        let rows = props
            .iter()
            .map(|(k, v)| PropertyRow {
                key: k.to_string(),
                value: PropertyValue::Text(v.to_string()),
            })
            .collect();
        (info, rows)
    }

    #[test]
    fn d260_bases_columns_are_every_key_once_and_missing_cells_are_empty() {
        let mut t = bases_table(&[
            note("b.md", &[("status", "done"), ("area", "x")]),
            note("a.md", &[("status", "open")]),
            note("c.md", &[]),
        ]);
        assert_eq!(t.columns, vec!["area".to_string(), "status".to_string()]);
        assert_eq!(t.rows[1].cells, vec![String::new(), "open".to_string()]);
        assert_eq!(t.rows[2].cells, vec![String::new(), String::new()]);
        sort_bases(&mut t, Some(1), true);
        let order: Vec<&str> = t.rows.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(
            order,
            vec!["b.md", "a.md", "c.md"],
            "done < open, empty last"
        );
        sort_bases(&mut t, None, false);
        let order: Vec<&str> = t.rows.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(order, vec!["c.md", "b.md", "a.md"]);
    }
}
