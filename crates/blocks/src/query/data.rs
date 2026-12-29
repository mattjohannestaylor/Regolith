//! What a query can see (REQ-QRY-12): rows built from the index and nothing else. The evaluator
//! takes a [`QueryData`]; [`IndexData`] builds it from an [`Index`] without reading any file, and
//! [`MemoryData`] holds rows directly, for tests and for the reference implementation.

use std::collections::{BTreeMap, BTreeSet};

use regolith_markdown_index::{HeadingRow, Index, TaskRow};
use regolith_markdown_syntax::{LinkFragment, LinkKind, PropertyValue};
use regolith_markdown_tasks::{Date, IndexedTask, View, tasks_from_rows};

use super::schema::Value;

/// One note.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteRow {
    /// Path in the vault.
    pub path: String,
    /// File name without extension.
    pub name: String,
    /// Folder path, empty at the root.
    pub folder: String,
    /// Title.
    pub title: String,
    /// Extension without the dot, lower case.
    pub ext: String,
    /// Modification time, seconds since the Unix epoch.
    pub modified_secs: i64,
    /// Size in bytes.
    pub size: u64,
    /// Tags.
    pub tags: Vec<String>,
    /// Aliases.
    pub aliases: Vec<String>,
    /// Frontmatter properties by key.
    pub props: Vec<(String, Value)>,
    /// Links written in this note.
    pub links_out: usize,
    /// Links to this note.
    pub links_in: usize,
    /// No links in or out.
    pub orphan: bool,
    /// Number of headings.
    pub headings: usize,
    /// Tasks not done and not cancelled.
    pub open_tasks: usize,
    /// Links in this note that resolve to nothing.
    pub unresolved_links: usize,
    /// Words.
    pub words: usize,
}

/// One task line with what a query needs to know about its place.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskItem {
    /// The task, with its note, line and line start.
    pub indexed: IndexedTask,
    /// File name of the note without extension.
    pub name: String,
    /// Folder of the note.
    pub folder: String,
    /// The nearest heading above the task, if any.
    pub heading: Option<String>,
}

/// One link.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkItem {
    /// The note containing it.
    pub source: String,
    /// The path it resolves to, or the target as written.
    pub target: String,
    /// Whether it resolves.
    pub resolved: bool,
    /// `wikilink`, `markdown` or `embed`.
    pub kind: &'static str,
    /// Written as an embed.
    pub embed: bool,
    /// The part after `#`, as text; empty if none.
    pub fragment: String,
}

/// One tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagItem {
    /// The tag, without `#`.
    pub tag: String,
    /// Notes carrying it or a tag nested under it.
    pub count: usize,
    /// Notes carrying exactly this tag.
    pub notes: usize,
}

/// One heading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadingItem {
    /// The text.
    pub text: String,
    /// Level 1 to 6.
    pub level: u8,
    /// The note.
    pub path: String,
}

/// The rows a query may read. Every method is a pure read of an already-built index.
pub trait QueryData {
    /// Changes when the content changes; part of the cache key (REQ-BLK-3).
    fn version(&self) -> u64;
    /// Notes in path order.
    fn notes(&self) -> Vec<NoteRow>;
    /// Tasks in path and line order.
    fn tasks(&self) -> Vec<TaskItem>;
    /// Links in note order, then source order.
    fn links(&self) -> Vec<LinkItem>;
    /// Tags in name order.
    fn tags(&self) -> Vec<TagItem>;
    /// Headings in note order, then source order.
    fn headings(&self) -> Vec<HeadingItem>;
    /// Saved task views (REQ-TASK-5), in name order.
    fn saved_views(&self) -> Vec<View>;
}

fn split_path(path: &str) -> (String, String, String) {
    let (folder, file) = match path.rsplit_once('/') {
        Some((f, n)) => (f.to_string(), n),
        None => (String::new(), path),
    };
    match file.rfind('.') {
        Some(i) if i > 0 => (
            folder,
            file[..i].to_string(),
            file[i + 1..].to_ascii_lowercase(),
        ),
        _ => (folder, file.to_string(), String::new()),
    }
}

fn property_item_text(v: PropertyValue) -> String {
    match v {
        PropertyValue::Text(s)
        | PropertyValue::Other(s)
        | PropertyValue::Date(s)
        | PropertyValue::DateTime(s) => s,
        PropertyValue::List(items) => items.join(", "),
        PropertyValue::TypedList(items) => items
            .into_iter()
            .map(property_item_text)
            .collect::<Vec<_>>()
            .join(", "),
        PropertyValue::Number(n) => {
            if n.fract() == 0.0 && n.abs() < 9.0e15 {
                format!("{}", n as i64)
            } else {
                n.to_string()
            }
        }
        PropertyValue::Checkbox(b) => b.to_string(),
    }
}

fn prop_value(v: PropertyValue) -> Value {
    match v {
        PropertyValue::Text(s) | PropertyValue::Other(s) => Value::Text(s),
        PropertyValue::List(l) => Value::List(l),
        PropertyValue::TypedList(items) => {
            Value::List(items.into_iter().map(property_item_text).collect())
        }
        PropertyValue::Number(n) => Value::Num(n),
        PropertyValue::Checkbox(b) => Value::Bool(b),
        PropertyValue::Date(s) => Date::parse(&s).map_or(Value::Text(s), Value::Date),
        PropertyValue::DateTime(s) => {
            let day = s.split('T').next().unwrap_or("");
            Date::parse(day).map_or(Value::Text(s), Value::Date)
        }
    }
}

fn fragment_text(f: &Option<LinkFragment>) -> String {
    match f {
        None => String::new(),
        Some(LinkFragment::Heading(parts)) => parts.join(" > "),
        Some(LinkFragment::Block(id)) => format!("^{id}"),
        Some(LinkFragment::Page(n)) => format!("page={n}"),
    }
}

/// Whether a task counts as open: not done and not cancelled.
pub fn is_open(status: char) -> bool {
    !matches!(status, 'x' | 'X' | '-')
}

/// A hash of the saved views, from their debug text (the same views always hash the same within a run).
fn views_stamp(views: &[View]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    format!("{views:?}").hash(&mut hasher);
    hasher.finish()
}

/// A [`QueryData`] over an index. Reads nothing but the index (REQ-QRY-12).
pub struct IndexData<'a> {
    index: &'a dyn Index,
    views: Vec<View>,
    /// A hash of the saved views, so a change to one changes the version of the copy (REQ-QRY-11).
    views_stamp: u64,
}

impl<'a> IndexData<'a> {
    /// Rows from `index`; `views` are the saved task views of the vault (`.regolith/views/`).
    pub fn new(index: &'a dyn Index, mut views: Vec<View>) -> Self {
        views.sort_by(|a, b| a.name.cmp(&b.name));
        let views_stamp = views_stamp(&views);
        IndexData {
            index,
            views,
            views_stamp,
        }
    }
}

impl QueryData for IndexData<'_> {
    /// The index's version and the saved views' stamp together: the cache of query results (REQ-BLK-3) must not
    /// keep rows a changed view no longer selects (REQ-QRY-11).
    fn version(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.index.version().hash(&mut hasher);
        self.views_stamp.hash(&mut hasher);
        hasher.finish()
    }

    fn notes(&self) -> Vec<NoteRow> {
        let infos = self.index.notes();
        let orphans: BTreeSet<String> = self.index.orphans().into_iter().collect();
        let mut open_tasks: BTreeMap<String, usize> = BTreeMap::new();
        for t in tasks_from_rows(&self.index.tasks()) {
            if is_open(t.task.status) {
                *open_tasks.entry(t.path.clone()).or_insert(0) += 1;
            }
        }
        infos
            .into_iter()
            .map(|n| {
                let (folder, name, ext) = split_path(&n.path);
                let out = self.index.links_from(&n.path);
                NoteRow {
                    props: self
                        .index
                        .properties(&n.path)
                        .into_iter()
                        .map(|p| (p.key, prop_value(p.value)))
                        .collect(),
                    links_out: out.len(),
                    unresolved_links: out.iter().filter(|l| l.target.is_none()).count(),
                    links_in: self.index.links_to(&n.path).len(),
                    orphan: orphans.contains(&n.path),
                    headings: self.index.headings(&n.path).len(),
                    open_tasks: open_tasks.get(&n.path).copied().unwrap_or(0),
                    modified_secs: n.mtime_ns.div_euclid(1_000_000_000) as i64,
                    size: n.size,
                    title: n.title,
                    tags: n.tags,
                    aliases: n.aliases,
                    words: n.words,
                    path: n.path,
                    name,
                    folder,
                    ext,
                }
            })
            .collect()
    }

    fn tasks(&self) -> Vec<TaskItem> {
        let mut rows: Vec<TaskRow> = self.index.tasks();
        rows.sort_by(|a, b| a.path.cmp(&b.path).then(a.line.cmp(&b.line)));
        let mut headings: BTreeMap<String, Vec<HeadingRow>> = BTreeMap::new();
        tasks_from_rows(&rows)
            .into_iter()
            .map(|t| {
                let hs = headings
                    .entry(t.path.clone())
                    .or_insert_with(|| self.index.headings(&t.path));
                let heading = hs
                    .iter()
                    .rfind(|h| h.range.start <= t.line_start)
                    .map(|h| h.text.clone());
                let (folder, name, _) = split_path(&t.path);
                TaskItem {
                    indexed: t,
                    name,
                    folder,
                    heading,
                }
            })
            .collect()
    }

    fn links(&self) -> Vec<LinkItem> {
        let mut out = Vec::new();
        for n in self.index.notes() {
            for l in self.index.links_from(&n.path) {
                out.push(LinkItem {
                    source: l.source,
                    resolved: l.target.is_some(),
                    target: l.target.unwrap_or(l.target_text),
                    kind: match l.kind {
                        LinkKind::Wikilink => "wikilink",
                        LinkKind::Markdown => "markdown",
                        LinkKind::Embed => "embed",
                    },
                    embed: l.kind == LinkKind::Embed,
                    fragment: fragment_text(&l.fragment),
                });
            }
        }
        out
    }

    fn tags(&self) -> Vec<TagItem> {
        tag_items(self.index.notes().iter().map(|n| n.tags.as_slice()))
    }

    fn headings(&self) -> Vec<HeadingItem> {
        let mut out = Vec::new();
        for n in self.index.notes() {
            for h in self.index.headings(&n.path) {
                out.push(HeadingItem {
                    text: h.text,
                    level: h.level,
                    path: n.path.clone(),
                });
            }
        }
        out
    }

    fn saved_views(&self) -> Vec<View> {
        self.views.clone()
    }
}

/// Count tags over the tag lists of notes: `notes` counts a note once for each tag it carries,
/// `count` also counts it for every parent of a nested tag.
pub fn tag_items<'a>(lists: impl Iterator<Item = &'a [String]>) -> Vec<TagItem> {
    let mut table: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for tags in lists {
        let exact: BTreeSet<&str> = tags.iter().map(String::as_str).collect();
        let mut all: BTreeSet<String> = BTreeSet::new();
        for t in &exact {
            for (i, c) in t.char_indices() {
                if c == '/' {
                    all.insert(t[..i].to_string());
                }
            }
            all.insert((*t).to_string());
        }
        for t in &all {
            table.entry(t.clone()).or_insert((0, 0)).1 += 1;
        }
        for t in &exact {
            table.entry((*t).to_string()).or_insert((0, 0)).0 += 1;
        }
    }
    table
        .into_iter()
        .map(|(tag, (notes, count))| TagItem { tag, count, notes })
        .collect()
}

/// A [`QueryData`] that holds its rows. The rows must already be in the orders the trait names.
#[derive(Clone, Debug, Default)]
pub struct MemoryData {
    /// The version.
    pub version: u64,
    /// Notes.
    pub notes: Vec<NoteRow>,
    /// Tasks.
    pub tasks: Vec<TaskItem>,
    /// Links.
    pub links: Vec<LinkItem>,
    /// Tags.
    pub tags: Vec<TagItem>,
    /// Headings.
    pub headings: Vec<HeadingItem>,
    /// Saved views.
    pub views: Vec<View>,
}

impl MemoryData {
    /// A copy of every row `data` offers, with its version. The copy owns its rows, so a drawing that runs on another
    /// thread can read it while the index goes on changing under the window (REQ-BLK-3, REQ-QRY-12).
    pub fn snapshot(data: &dyn QueryData) -> MemoryData {
        MemoryData {
            version: data.version(),
            notes: data.notes(),
            tasks: data.tasks(),
            links: data.links(),
            tags: data.tags(),
            headings: data.headings(),
            views: data.saved_views(),
        }
    }
}

impl QueryData for MemoryData {
    fn version(&self) -> u64 {
        self.version
    }
    fn notes(&self) -> Vec<NoteRow> {
        self.notes.clone()
    }
    fn tasks(&self) -> Vec<TaskItem> {
        self.tasks.clone()
    }
    fn links(&self) -> Vec<LinkItem> {
        self.links.clone()
    }
    fn tags(&self) -> Vec<TagItem> {
        self.tags.clone()
    }
    fn headings(&self) -> Vec<HeadingItem> {
        self.headings.clone()
    }
    fn saved_views(&self) -> Vec<View> {
        self.views.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_split_into_folder_name_and_extension() {
        assert_eq!(
            split_path("a/b/Note.MD"),
            ("a/b".into(), "Note".into(), "md".into())
        );
        assert_eq!(
            split_path("Note.md"),
            (String::new(), "Note".into(), "md".into())
        );
        assert_eq!(
            split_path("a/.hidden"),
            ("a".into(), ".hidden".into(), String::new())
        );
        assert_eq!(
            split_path("a/noext"),
            ("a".into(), "noext".into(), String::new())
        );
        assert_eq!(
            split_path("a.b/c.d.md"),
            ("a.b".into(), "c.d".into(), "md".into())
        );
    }

    #[test]
    fn tags_count_exactly_and_with_their_children() {
        let lists: Vec<Vec<String>> = vec![
            vec!["work".into(), "work/sub".into()],
            vec!["work/sub".into(), "work/sub".into()],
            vec!["home".into()],
            vec!["work/other/deep".into()],
        ];
        let items = tag_items(lists.iter().map(Vec::as_slice));
        let get = |t: &str| {
            items
                .iter()
                .find(|i| i.tag == t)
                .map(|i| (i.notes, i.count))
        };
        assert_eq!(
            get("work"),
            Some((1, 3)),
            "one note carries it, three notes carry it or a child"
        );
        assert_eq!(get("work/sub"), Some((2, 2)));
        assert_eq!(get("work/other"), Some((0, 1)));
        assert_eq!(get("work/other/deep"), Some((1, 1)));
        assert_eq!(get("home"), Some((1, 1)));
        let names: Vec<&str> = items.iter().map(|i| i.tag.as_str()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted, "name order");
    }

    #[test]
    fn open_means_neither_done_nor_cancelled() {
        for (c, open) in [
            (' ', true),
            ('/', true),
            ('>', true),
            ('x', false),
            ('X', false),
            ('-', false),
        ] {
            assert_eq!(is_open(c), open, "{c:?}");
        }
    }

    #[test]
    fn property_values_map_to_query_values() {
        assert_eq!(prop_value(PropertyValue::Number(3.0)), Value::Num(3.0));
        assert_eq!(prop_value(PropertyValue::Checkbox(true)), Value::Bool(true));
        assert_eq!(
            prop_value(PropertyValue::List(vec!["a".into()])),
            Value::List(vec!["a".into()])
        );
        assert_eq!(
            prop_value(PropertyValue::Date("2026-10-29".into())),
            Value::Date(Date {
                year: 2026,
                month: 10,
                day: 29
            })
        );
        assert_eq!(
            prop_value(PropertyValue::DateTime("2026-10-29T08:30".into())),
            Value::Date(Date {
                year: 2026,
                month: 10,
                day: 29
            })
        );
        assert_eq!(
            prop_value(PropertyValue::Date("not a date".into())),
            Value::Text("not a date".into())
        );
        assert_eq!(
            prop_value(PropertyValue::Other("x".into())),
            Value::Text("x".into())
        );
    }

    #[test]
    fn fragments_are_written_as_text() {
        assert_eq!(fragment_text(&None), "");
        assert_eq!(
            fragment_text(&Some(LinkFragment::Heading(vec!["A".into(), "B".into()]))),
            "A > B"
        );
        assert_eq!(
            fragment_text(&Some(LinkFragment::Block("x1".into()))),
            "^x1"
        );
        assert_eq!(fragment_text(&Some(LinkFragment::Page(3))), "page=3");
    }

    /// Compile-time check: a drawing thread holds a snapshot, so it must be `Send` and `Sync`.
    fn assert_send_sync<T: Send + Sync>() {}

    #[test]
    fn a_snapshot_copies_every_row_and_the_version_and_can_cross_threads() {
        assert_send_sync::<MemoryData>();
        let note = |path: &str| NoteRow {
            path: path.to_string(),
            name: path.trim_end_matches(".md").to_string(),
            folder: String::new(),
            title: path.to_string(),
            ext: "md".to_string(),
            modified_secs: 0,
            size: 0,
            tags: vec!["demo".to_string()],
            aliases: Vec::new(),
            props: Vec::new(),
            links_out: 0,
            links_in: 0,
            orphan: true,
            headings: 0,
            open_tasks: 0,
            unresolved_links: 0,
            words: 0,
        };
        let source = MemoryData {
            version: 7,
            notes: vec![note("a.md"), note("b.md")],
            ..MemoryData::default()
        };
        let copy = MemoryData::snapshot(&source);
        assert_eq!(copy.version(), 7);
        assert_eq!(copy.notes(), source.notes());
        assert_eq!(copy.tags(), source.tags());
        assert!(copy.tasks().is_empty() && copy.links().is_empty() && copy.headings().is_empty());
    }
}
