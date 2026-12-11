//! A small TOML subset reader and line-preserving editor, shared by settings, themes and hotkeys.
//!
//! Supported: comments, blank lines, `[table]` headers (dotted names allowed), and `key = value` lines
//! with booleans, integers, floats, basic strings and single-line arrays of those. Anything else is a
//! parse error, which the callers report as such.

use crate::contract::Value;

/// One line of a file.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Line {
    /// A comment or a blank line, kept as written.
    Raw(String),
    /// A `[table]` header.
    Table(String),
    /// A `key = value` line.
    Entry {
        key: String,
        value: Value,
        raw: String,
    },
}

pub(crate) fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

pub(crate) fn value_text(v: &Value) -> String {
    match v {
        Value::Bool(b) => b.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => format!("{f:?}"),
        Value::Str(s) => quote(s),
        Value::List(items) => format!(
            "[{}]",
            items.iter().map(value_text).collect::<Vec<_>>().join(", ")
        ),
    }
}

fn read_string(s: &str) -> Result<(String, &str), String> {
    let mut chars = s.char_indices();
    chars.next();
    let mut out = String::new();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Ok((out, &s[i + 1..])),
            '\\' => match chars.next() {
                Some((_, 'n')) => out.push('\n'),
                Some((_, 't')) => out.push('\t'),
                Some((_, '"')) => out.push('"'),
                Some((_, '\\')) => out.push('\\'),
                _ => return Err("unknown escape in a string".to_string()),
            },
            other => out.push(other),
        }
    }
    Err("unterminated string".to_string())
}

/// Parse a value; returns it and the text after it.
fn parse_value_prefix(text: &str) -> Result<(Value, &str), String> {
    let t = text.trim_start();
    if t.starts_with('"') {
        let (s, rest) = read_string(t)?;
        return Ok((Value::Str(s), rest));
    }
    if let Some(inner) = t.strip_prefix('[') {
        let mut rest = inner.trim_start();
        let mut items = Vec::new();
        loop {
            if let Some(after) = rest.strip_prefix(']') {
                return Ok((Value::List(items), after));
            }
            let (v, after) = parse_value_prefix(rest)?;
            items.push(v);
            rest = after.trim_start();
            if let Some(after) = rest.strip_prefix(',') {
                rest = after.trim_start();
            } else if !rest.starts_with(']') {
                return Err("expected , or ] in an array".to_string());
            }
        }
    }
    let end = t
        .find(|c: char| c == ',' || c == ']' || c == '#' || c.is_whitespace())
        .unwrap_or(t.len());
    let word = &t[..end];
    let rest = &t[end..];
    let v = match word {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        w => {
            let clean = w.replace('_', "");
            if let Ok(i) = clean.parse::<i64>() {
                Value::Int(i)
            } else if let Ok(f) = clean.parse::<f64>() {
                Value::Float(f)
            } else {
                return Err(format!("cannot read the value {w:?}"));
            }
        }
    };
    Ok((v, rest))
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        && !name.starts_with('.')
        && !name.ends_with('.')
}

/// Read a whole file into lines. A key written twice under the same table is a parse
/// error, as TOML requires: settings take the first copy and the keymap the last, so
/// accepting both would let one file mean two things (audit D3).
pub(crate) fn parse(text: &str) -> Result<Vec<Line>, String> {
    let mut out = Vec::new();
    let mut table = String::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for raw in text.lines() {
        let t = raw.trim();
        if t.is_empty() || t.starts_with('#') {
            out.push(Line::Raw(raw.to_string()));
        } else if let Some(inner) = t.strip_prefix('[') {
            let name = inner
                .strip_suffix(']')
                .ok_or_else(|| format!("cannot read the line {t:?}"))?;
            if !valid_name(name) {
                return Err(format!("bad table name in {t:?}"));
            }
            table = name.to_string();
            out.push(Line::Table(table.clone()));
        } else {
            let (key, rest) = t
                .split_once('=')
                .ok_or_else(|| format!("cannot read the line {t:?}"))?;
            let key = key.trim();
            let key = if key.starts_with('"') {
                read_string(key).map(|(s, _)| s)?
            } else if valid_name(key) {
                key.to_string()
            } else {
                return Err(format!("bad key {key:?}"));
            };
            let (value, after) = parse_value_prefix(rest)?;
            let after = after.trim();
            if !after.is_empty() && !after.starts_with('#') {
                return Err(format!("text after the value in {t:?}"));
            }
            let full = full_key(&table, &key);
            if !seen.insert(full.clone()) {
                return Err(format!("duplicate key {full:?} in {t:?}"));
            }
            out.push(Line::Entry {
                key,
                value,
                raw: raw.to_string(),
            });
        }
    }
    Ok(out)
}

/// The full dotted key of each entry.
pub(crate) fn full_key(table: &str, key: &str) -> String {
    if table.is_empty() {
        key.to_string()
    } else {
        format!("{table}.{key}")
    }
}

/// Write a key for a line: quoted when it is not a plain name.
pub(crate) fn key_text(key: &str) -> String {
    if !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    {
        key.to_string()
    } else {
        quote(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_and_comments_parse() {
        let lines = parse("# c\nx = 1\n[t]\ny = \"a b\" # why\nz = [1.5, 2]\n").expect("parses");
        assert_eq!(lines.len(), 5);
        assert!(
            matches!(&lines[3], Line::Entry { key, value: Value::Str(s), .. } if key == "y" && s == "a b")
        );
        assert!(matches!(&lines[4], Line::Entry { value: Value::List(l), .. } if l.len() == 2));
    }

    #[test]
    fn junk_is_an_error() {
        for bad in ["[[[", "x", "x = ", "x = nope", "[a b]", "x = 1 2"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_duplicate_key_is_an_error_but_the_same_leaf_in_two_tables_is_not() {
        for dup in [
            "x = 1\nx = 2\n",
            "[a]\nx = 1\nx = 2\n",
            // A table reopened later still holds the first copy of its keys.
            "[a]\nx = 1\n[b]\ny = 2\n[a]\nx = 3\n",
            // A dotted top-level key and the table spelling are the same full key.
            "a.b = 1\n[a]\nb = 2\n",
        ] {
            let error = parse(dup).expect_err(dup);
            assert!(error.contains("duplicate key"), "{dup}: {error}");
        }
        parse("x = 1\n[a]\nx = 2\n[b]\nx = 3\n").expect("one leaf per table parses");
        parse("[a]\nx = 1\n[b]\ny = 2\n[a]\ny = 3\n").expect("distinct keys parse");
    }
}
