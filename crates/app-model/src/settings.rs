//! Layered settings in TOML (REQ-SET-1, REQ-SET-3): an editing document that keeps comments and
//! unknown keys, validation against the known settings, and layer resolution.

use crate::contract::{SettingIssue, SettingSpec, SettingsDoc, SettingsError, Value};
use crate::tomlite::{self, Line, full_key, key_text, value_text};

pub(crate) fn known() -> Vec<SettingSpec> {
    let s = |key: &'static str| SettingSpec {
        key,
        default: Value::Str(String::new()),
        min: None,
        max: None,
    };
    vec![
        SettingSpec {
            key: "appearance.theme",
            default: Value::Str("auto".to_string()),
            min: None,
            max: None,
        },
        SettingSpec {
            key: "appearance.ui_scale",
            default: Value::Float(1.0),
            min: Some(0.5),
            max: Some(3.0),
        },
        // SET-5: the type-only sibling of `appearance.ui_scale`. The app writes both; the contract
        // owns their names and range.
        SettingSpec {
            key: "appearance.text_scale",
            default: Value::Float(1.0),
            min: Some(0.5),
            max: Some(3.0),
        },
        SettingSpec {
            key: "appearance.reduced_motion",
            default: Value::Bool(false),
            min: None,
            max: None,
        },
        s("fonts.prose"),
        s("fonts.code"),
        s("fonts.ui"),
        SettingSpec {
            key: "editor.line_length",
            default: Value::Int(80),
            min: Some(20.0),
            max: Some(400.0),
        },
        // Rich blocks (6.18.12 WP 11, REQ-BLK-3, REQ-QRY-6): how long a block may take to draw
        // before it shows a timeout error, and how many rows a query block shows by default.
        SettingSpec {
            key: "blocks.timeout_ms",
            default: Value::Int(2000),
            min: Some(100.0),
            max: Some(60000.0),
        },
        SettingSpec {
            key: "blocks.query.limit_default",
            default: Value::Int(200),
            min: Some(1.0),
            max: Some(5000.0),
        },
    ]
}

/// Whether `value` suits `spec`: the right type and inside the range.
fn problem(spec: &SettingSpec, value: &Value) -> Option<String> {
    let number = match (&spec.default, value) {
        (Value::Bool(_), Value::Bool(_)) | (Value::Str(_), Value::Str(_)) => return None,
        (Value::Int(_), Value::Int(i)) => *i as f64,
        (Value::Float(_), Value::Float(f)) => *f,
        (Value::Float(_), Value::Int(i)) => *i as f64,
        (_, other) => {
            return Some(format!(
                "expected {}, found {}",
                kind(&spec.default),
                kind(other)
            ));
        }
    };
    if !number.is_finite() {
        return Some(format!("{number} is not a finite number"));
    }
    if let Some(min) = spec.min
        && number < min
    {
        return Some(format!("{number} is below the minimum {min}"));
    }
    if let Some(max) = spec.max
        && number > max
    {
        return Some(format!("{number} is above the maximum {max}"));
    }
    None
}

fn kind(v: &Value) -> &'static str {
    match v {
        Value::Bool(_) => "a boolean",
        Value::Int(_) => "an integer",
        Value::Float(_) => "a number",
        Value::Str(_) => "a string",
        Value::List(_) => "a list",
    }
}

struct Doc {
    lines: Vec<Line>,
}

pub(crate) fn parse(text: &str) -> Result<Box<dyn SettingsDoc>, SettingsError> {
    Ok(Box::new(Doc {
        lines: tomlite::parse(text).map_err(SettingsError::Parse)?,
    }))
}

pub(crate) fn defaults() -> Box<dyn SettingsDoc> {
    let mut doc = Doc { lines: Vec::new() };
    for spec in known() {
        doc.set(spec.key, spec.default);
    }
    Box::new(doc)
}

impl Doc {
    /// (line index, full key) of every entry.
    fn entries(&self) -> Vec<(usize, String)> {
        let mut table = String::new();
        let mut out = Vec::new();
        for (i, line) in self.lines.iter().enumerate() {
            match line {
                Line::Table(t) => table = t.clone(),
                Line::Entry { key, .. } => out.push((i, full_key(&table, key))),
                Line::Raw(_) => {}
            }
        }
        out
    }
}

impl SettingsDoc for Doc {
    fn get(&self, key: &str) -> Option<Value> {
        let (i, _) = self.entries().into_iter().find(|(_, k)| k == key)?;
        match &self.lines[i] {
            Line::Entry { value, .. } => Some(value.clone()),
            _ => None,
        }
    }

    fn set(&mut self, key: &str, value: Value) {
        let text = value_text(&value);
        if let Some((i, _)) = self.entries().into_iter().find(|(_, k)| k == key) {
            if let Line::Entry { key: name, .. } = &self.lines[i] {
                let raw = format!("{} = {text}", key_text(name));
                self.lines[i] = Line::Entry {
                    key: name.clone(),
                    value,
                    raw,
                };
            }
            return;
        }
        let (table, name) = match key.rfind('.') {
            Some(p) => (&key[..p], &key[p + 1..]),
            None => ("", key),
        };
        let entry = Line::Entry {
            key: name.to_string(),
            value,
            raw: format!("{} = {text}", key_text(name)),
        };
        if table.is_empty() {
            // Top-level keys go before the first table.
            let at = self
                .lines
                .iter()
                .position(|l| matches!(l, Line::Table(_)))
                .unwrap_or(self.lines.len());
            self.lines.insert(at, entry);
            if at < self.lines.len() - 1
                && !matches!(self.lines[at + 1], Line::Raw(ref r) if r.trim().is_empty())
            {
                self.lines.insert(at + 1, Line::Raw(String::new()));
            }
            return;
        }
        // After the last line of an existing section, else a new section at the end.
        let mut section_end: Option<usize> = None;
        let mut current = String::new();
        for (i, l) in self.lines.iter().enumerate() {
            match l {
                Line::Table(t) => current = t.clone(),
                Line::Entry { .. } if current == table => section_end = Some(i),
                _ => {}
            }
            if matches!(l, Line::Table(t) if t == table) && section_end.is_none() {
                section_end = Some(i);
            }
        }
        match section_end {
            Some(i) => self.lines.insert(i + 1, entry),
            None => {
                if !self.lines.is_empty() {
                    self.lines.push(Line::Raw(String::new()));
                }
                self.lines.push(Line::Table(table.to_string()));
                self.lines.push(entry);
            }
        }
    }

    fn remove(&mut self, key: &str) -> bool {
        match self.entries().into_iter().find(|(_, k)| k == key) {
            Some((i, _)) => {
                self.lines.remove(i);
                true
            }
            None => false,
        }
    }

    fn to_toml(&self) -> String {
        let mut out = String::new();
        for l in &self.lines {
            match l {
                Line::Raw(r) => out.push_str(r),
                Line::Table(t) => out.push_str(&format!("[{t}]")),
                Line::Entry { raw, .. } => out.push_str(raw),
            }
            out.push('\n');
        }
        out
    }

    fn validate(&self) -> Vec<SettingIssue> {
        let specs = known();
        let mut out = Vec::new();
        for (i, key) in self.entries() {
            let Some(spec) = specs.iter().find(|s| s.key == key) else {
                continue;
            };
            if let Line::Entry { value, .. } = &self.lines[i]
                && let Some(p) = problem(spec, value)
            {
                out.push(SettingIssue { key, problem: p });
            }
        }
        out
    }
}

/// The value of `key`: the last layer that has a usable one wins (REQ-SET-1).
pub(crate) fn resolve(layers: &[&dyn SettingsDoc], key: &str) -> Option<Value> {
    let specs = known();
    let spec = specs.iter().find(|s| s.key == key);
    for layer in layers.iter().rev() {
        if let Some(v) = layer.get(key) {
            match spec {
                Some(s) if problem(s, &v).is_some() => continue,
                _ => return Some(v),
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_keep_comments_and_unknown_keys() {
        let mut d = parse("# mine\nfuture = true\n\n[appearance]\n# keep\nui_scale = 1.5\n")
            .expect("parses");
        d.set("appearance.ui_scale", Value::Float(2.0));
        d.set("appearance.theme", Value::Str("dark".to_string()));
        let out = d.to_toml();
        assert!(out.contains("# mine") && out.contains("# keep") && out.contains("future = true"));
        let again = parse(&out).expect("reparses");
        assert_eq!(again.get("appearance.ui_scale"), Some(Value::Float(2.0)));
        assert_eq!(
            again.get("appearance.theme"),
            Some(Value::Str("dark".to_string()))
        );
    }

    #[test]
    fn a_new_section_is_appended() {
        let mut d = parse("").expect("parses");
        d.set("fonts.prose", Value::Str("Charter".to_string()));
        assert_eq!(d.to_toml(), "[fonts]\nprose = \"Charter\"\n");
    }
}
