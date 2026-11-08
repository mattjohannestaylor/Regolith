//! The fields of each query source and their types (6.18.7, REQ-QRY-2). A query can reach these
//! fields and nothing else (REQ-QRY-12).

use regolith_markdown_tasks::Date;

/// The type of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldType {
    /// Text.
    Text,
    /// A number.
    Num,
    /// `true` or `false`.
    Bool,
    /// A calendar date.
    Date,
    /// An instant (a file's modification time).
    DateTime,
    /// A list of text values (tags, aliases).
    List,
    /// A property whose type depends on the note: `props.<key>`.
    Any,
}

impl FieldType {
    /// A word for messages.
    pub fn word(self) -> &'static str {
        match self {
            FieldType::Text => "text",
            FieldType::Num => "number",
            FieldType::Bool => "true or false",
            FieldType::Date => "date",
            FieldType::DateTime => "date and time",
            FieldType::List => "list",
            FieldType::Any => "property",
        }
    }
}

/// One field of a source.
#[derive(Clone, Copy, Debug)]
pub struct FieldDef {
    /// The name used in a query.
    pub name: &'static str,
    /// Its type.
    pub ty: FieldType,
}

const fn f(name: &'static str, ty: FieldType) -> FieldDef {
    FieldDef { name, ty }
}

use FieldType::{Bool, DateTime, List, Num, Text};
const D: FieldType = FieldType::Date;

/// Field indexes of the `notes` source.
pub mod note {
    /// `path`
    pub const PATH: usize = 0;
    /// `name`
    pub const NAME: usize = 1;
    /// `folder`
    pub const FOLDER: usize = 2;
    /// `title`
    pub const TITLE: usize = 3;
    /// `ext`
    pub const EXT: usize = 4;
    /// `modified`
    pub const MODIFIED: usize = 5;
    /// `size`
    pub const SIZE: usize = 6;
    /// `tags`
    pub const TAGS: usize = 7;
    /// `aliases`
    pub const ALIASES: usize = 8;
    /// `links_out`
    pub const LINKS_OUT: usize = 9;
    /// `links_in`
    pub const LINKS_IN: usize = 10;
    /// `orphan`
    pub const ORPHAN: usize = 11;
    /// `headings`
    pub const HEADINGS: usize = 12;
    /// `open_tasks`
    pub const OPEN_TASKS: usize = 13;
    /// `unresolved_links`
    pub const UNRESOLVED_LINKS: usize = 14;
    /// `words`
    pub const WORDS: usize = 15;
}

/// Field indexes of the `tasks` source.
pub mod task {
    /// `text`
    pub const TEXT: usize = 0;
    /// `status`
    pub const STATUS: usize = 1;
    /// `done`
    pub const DONE: usize = 2;
    /// `open`
    pub const OPEN: usize = 3;
    /// `due`
    pub const DUE: usize = 4;
    /// `start`
    pub const START: usize = 5;
    /// `scheduled`
    pub const SCHEDULED: usize = 6;
    /// `created`
    pub const CREATED: usize = 7;
    /// `done_date`
    pub const DONE_DATE: usize = 8;
    /// `priority`
    pub const PRIORITY: usize = 9;
    /// `tags`
    pub const TAGS: usize = 10;
    /// `recurrence`
    pub const RECURRENCE: usize = 11;
    /// `path`
    pub const PATH: usize = 12;
    /// `name`
    pub const NAME: usize = 13;
    /// `folder`
    pub const FOLDER: usize = 14;
    /// `line`
    pub const LINE: usize = 15;
    /// `heading`
    pub const HEADING: usize = 16;
}

/// Field indexes of the `links` source.
pub mod link {
    /// `source`
    pub const SOURCE: usize = 0;
    /// `target`
    pub const TARGET: usize = 1;
    /// `resolved`
    pub const RESOLVED: usize = 2;
    /// `kind`
    pub const KIND: usize = 3;
    /// `embed`
    pub const EMBED: usize = 4;
    /// `fragment`
    pub const FRAGMENT: usize = 5;
    /// `broken`
    pub const BROKEN: usize = 6;
}

/// Field indexes of the `tags` source.
pub mod tag {
    /// `tag`
    pub const TAG: usize = 0;
    /// `count`
    pub const COUNT: usize = 1;
    /// `notes`
    pub const NOTES: usize = 2;
}

/// Field indexes of the `headings` source.
pub mod heading {
    /// `text`
    pub const TEXT: usize = 0;
    /// `level`
    pub const LEVEL: usize = 1;
    /// `path`
    pub const PATH: usize = 2;
}

/// `notes` fields, in the order of [`note`].
pub const NOTE_FIELDS: &[FieldDef] = &[
    f("path", Text),
    f("name", Text),
    f("folder", Text),
    f("title", Text),
    f("ext", Text),
    f("modified", DateTime),
    f("size", Num),
    f("tags", List),
    f("aliases", List),
    f("links_out", Num),
    f("links_in", Num),
    f("orphan", Bool),
    f("headings", Num),
    f("open_tasks", Num),
    f("unresolved_links", Num),
    f("words", Num),
];

/// `tasks` fields, in the order of [`task`].
pub const TASK_FIELDS: &[FieldDef] = &[
    f("text", Text),
    f("status", Text),
    f("done", Bool),
    f("open", Bool),
    f("due", D),
    f("start", D),
    f("scheduled", D),
    f("created", D),
    f("done_date", D),
    f("priority", Num),
    f("tags", List),
    f("recurrence", Text),
    f("path", Text),
    f("name", Text),
    f("folder", Text),
    f("line", Num),
    f("heading", Text),
];

/// `links` fields, in the order of [`link`].
pub const LINK_FIELDS: &[FieldDef] = &[
    f("source", Text),
    f("target", Text),
    f("resolved", Bool),
    f("kind", Text),
    f("embed", Bool),
    f("fragment", Text),
    f("broken", Bool),
];

/// `tags` fields, in the order of [`tag`].
pub const TAG_FIELDS: &[FieldDef] = &[f("tag", Text), f("count", Num), f("notes", Num)];

/// `headings` fields, in the order of [`heading`].
pub const HEADING_FIELDS: &[FieldDef] = &[f("text", Text), f("level", Num), f("path", Text)];

/// The kind of rows a source has. `view:<n>` has task rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    /// One row per note.
    Notes,
    /// One row per task line.
    Tasks,
    /// One row per link.
    Links,
    /// One row per tag.
    Tags,
    /// One row per heading.
    Headings,
}

impl RowKind {
    /// The fields of rows of this kind.
    pub fn fields(self) -> &'static [FieldDef] {
        match self {
            RowKind::Notes => NOTE_FIELDS,
            RowKind::Tasks => TASK_FIELDS,
            RowKind::Links => LINK_FIELDS,
            RowKind::Tags => TAG_FIELDS,
            RowKind::Headings => HEADING_FIELDS,
        }
    }

    /// The index of a field by name.
    pub fn lookup(self, name: &str) -> Option<usize> {
        self.fields().iter().position(|f| f.name == name)
    }

    /// The name of the source in a query.
    pub fn word(self) -> &'static str {
        match self {
            RowKind::Notes => "notes",
            RowKind::Tasks => "tasks",
            RowKind::Links => "links",
            RowKind::Tags => "tags",
            RowKind::Headings => "headings",
        }
    }

    /// Fields shown by `list` and `table` when `columns` is not given.
    pub fn default_columns(self) -> &'static [usize] {
        match self {
            RowKind::Notes => &[note::NAME, note::FOLDER, note::MODIFIED, note::TAGS],
            RowKind::Tasks => &[task::TEXT, task::DUE, task::PRIORITY, task::NAME],
            RowKind::Links => &[link::SOURCE, link::TARGET, link::KIND],
            RowKind::Tags => &[tag::TAG, tag::COUNT],
            RowKind::Headings => &[heading::TEXT, heading::LEVEL, heading::PATH],
        }
    }
}

/// The numeric value of a priority name, so that `priority: high` and `sort: [-priority]` work.
/// Higher is more important: highest is 5, lowest is 1.
pub fn priority_number(name: &str) -> Option<f64> {
    match name.trim().to_lowercase().as_str() {
        "highest" => Some(5.0),
        "high" => Some(4.0),
        "medium" => Some(3.0),
        "low" => Some(2.0),
        "lowest" => Some(1.0),
        _ => None,
    }
}

/// A typed value of a field.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// No value (a missing date, a missing property).
    Null,
    /// Text.
    Text(String),
    /// A number.
    Num(f64),
    /// A boolean.
    Bool(bool),
    /// A day.
    Date(Date),
    /// An instant, seconds since the Unix epoch.
    Time(i64),
    /// Text items.
    List(Vec<String>),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexes_match_the_field_tables() {
        assert_eq!(NOTE_FIELDS[note::WORDS].name, "words");
        assert_eq!(NOTE_FIELDS[note::MODIFIED].name, "modified");
        assert_eq!(NOTE_FIELDS[note::UNRESOLVED_LINKS].name, "unresolved_links");
        assert_eq!(NOTE_FIELDS[note::TAGS].ty, FieldType::List);
        assert_eq!(NOTE_FIELDS.len(), 16);
        assert_eq!(TASK_FIELDS[task::HEADING].name, "heading");
        assert_eq!(TASK_FIELDS[task::DONE_DATE].name, "done_date");
        assert_eq!(TASK_FIELDS[task::PRIORITY].ty, FieldType::Num);
        assert_eq!(TASK_FIELDS.len(), 17);
        assert_eq!(LINK_FIELDS[link::BROKEN].name, "broken");
        assert_eq!(LINK_FIELDS.len(), 7);
        assert_eq!(TAG_FIELDS[tag::NOTES].name, "notes");
        assert_eq!(HEADING_FIELDS[heading::PATH].name, "path");
    }

    #[test]
    fn the_fields_are_those_of_the_specification() {
        let names = |k: RowKind| {
            k.fields()
                .iter()
                .map(|f| f.name)
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert_eq!(
            names(RowKind::Notes),
            "path name folder title ext modified size tags aliases links_out links_in orphan headings open_tasks unresolved_links words"
        );
        assert_eq!(
            names(RowKind::Tasks),
            "text status done open due start scheduled created done_date priority tags recurrence path name folder line heading"
        );
        assert_eq!(
            names(RowKind::Links),
            "source target resolved kind embed fragment broken"
        );
        assert_eq!(names(RowKind::Tags), "tag count notes");
        assert_eq!(names(RowKind::Headings), "text level path");
    }

    #[test]
    fn lookup_and_default_columns_agree() {
        assert_eq!(RowKind::Tasks.lookup("due"), Some(task::DUE));
        assert_eq!(RowKind::Notes.lookup("due"), None);
        for k in [
            RowKind::Notes,
            RowKind::Tasks,
            RowKind::Links,
            RowKind::Tags,
            RowKind::Headings,
        ] {
            for &c in k.default_columns() {
                assert!(c < k.fields().len());
            }
            assert_eq!(k.lookup(k.fields()[0].name), Some(0));
        }
    }

    #[test]
    fn priority_names_order_from_highest_to_lowest() {
        assert_eq!(priority_number("Highest"), Some(5.0));
        assert!(priority_number("high") > priority_number("medium"));
        assert!(priority_number("low") > priority_number("lowest"));
        assert_eq!(priority_number("urgent"), None);
    }
}
