//! The template picker (REQ-TPL-5): a searchable list that uses the quick switcher's matcher, and the
//! local clock that fills `{{date}}` and `{{time}}`.

use jiff::Zoned;
use regolith_markdown_index::switch_match_score;
use regolith_markdown_vault_core::{CivilDate, CivilDateTime};

/// One row of the picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateChoice {
    /// The template note's path.
    pub path: String,
    /// The name shown: the file name without `.md`.
    pub name: String,
    /// Match score; 0 when the query is empty.
    pub score: u32,
}

fn display_name(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    file.strip_suffix(".md").unwrap_or(file).to_string()
}

/// The picker's rows for `query`: every template while the query is empty (by name), otherwise the
/// ones the quick switcher's matcher accepts, best first, ties by name.
pub fn template_choices(templates: &[String], query: &str) -> Vec<TemplateChoice> {
    let mut rows: Vec<TemplateChoice> = Vec::new();
    for path in templates {
        let name = display_name(path);
        if query.trim().is_empty() {
            rows.push(TemplateChoice {
                path: path.clone(),
                name,
                score: 0,
            });
        } else if let Some(score) = switch_match_score(query, &name) {
            rows.push(TemplateChoice {
                path: path.clone(),
                name,
                score,
            });
        }
    }
    rows.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.path.cmp(&b.path))
    });
    rows
}

/// The civil date and time of a zoned instant, as the template expander wants it.
pub fn civil_from_zoned(z: &Zoned) -> CivilDateTime {
    let dt = z.datetime();
    CivilDateTime {
        date: CivilDate {
            year: i32::from(dt.year()),
            month: dt.month() as u8,
            day: dt.day() as u8,
        },
        hour: dt.hour() as u8,
        minute: dt.minute() as u8,
        second: dt.second() as u8,
    }
}

/// Now, in the local time zone of this computer (REQ-TPL-5).
pub fn local_now() -> CivilDateTime {
    civil_from_zoned(&Zoned::now())
}
