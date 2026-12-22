//! How the Properties panel shows, edits and adds frontmatter values (D360). Plain functions over the note's
//! text: nothing here parses the YAML and writes it back (P2), an edit replaces one value and an addition
//! inserts one line.

/// The items of a block list (`- a` lines); `None` when the value is anything else.
fn block_items(raw: &str) -> Option<Vec<&str>> {
    if !raw.contains('\n') {
        return None;
    }
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            line.strip_prefix('-')
                .filter(|rest| rest.is_empty() || rest.starts_with(' '))
                .map(str::trim)
        })
        .collect()
}

/// The text between matching quotes, or the value itself.
fn unquoted(value: &str) -> &str {
    ['"', '\'']
        .into_iter()
        .find_map(|q| {
            value
                .strip_prefix(q)?
                .strip_suffix(q)
                .filter(|inner| !inner.contains([q, '\\']))
        })
        .unwrap_or(value)
}

/// A value as a person reads it: no brackets, list dashes or quotes.
pub fn shown(raw: &str) -> String {
    let raw = raw.trim_end();
    if let Some(items) = block_items(raw) {
        return items
            .into_iter()
            .map(unquoted)
            .collect::<Vec<_>>()
            .join(", ");
    }
    let value = raw.trim();
    if let Some(inner) = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
        // A quoted item may hold a comma, so a list with quotes stays as it is written.
        if !inner.contains(['"', '\'']) {
            return inner
                .split(',')
                .map(str::trim)
                .collect::<Vec<_>>()
                .join(", ");
        }
        return inner.trim().to_string();
    }
    unquoted(value)
        .lines()
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The one line the edit box starts with, or `None` for a value that one line cannot hold: nested maps, text
/// blocks and lists with comments are edited in the note.
pub fn one_line(raw: &str) -> Option<String> {
    if !raw.contains('\n') {
        return Some(raw.to_string());
    }
    let items = block_items(raw)?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let quoted = item.starts_with(['"', '\'']);
        if !quoted && (item.contains(": ") || item.ends_with(':') || item.contains(" #")) {
            return None;
        }
        if item.starts_with(['[', '{', '&', '*', '|', '>', '!']) {
            return None;
        }
        out.push(
            if !quoted && item.contains([',', '[', ']', '{', '}', '"', '\\']) {
                format!("\"{}\"", item.replace('\\', "\\\\").replace('"', "\\\""))
            } else {
                item.to_string()
            },
        );
    }
    Some(format!("[{}]", out.join(", ")))
}

/// Where a typed `name: value` goes and the exact text to insert, or the catalog key of the reason it cannot.
/// `names` are the keys the note has.
pub fn addition(
    text: &str,
    names: &[String],
    typed: &str,
) -> Result<(usize, String), &'static str> {
    let (name, value) = typed.split_once(':').unwrap_or((typed, ""));
    let (name, value) = (name.trim(), value.trim());
    let plain = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | ' ' | '.' | '/');
    if !name.starts_with(char::is_alphanumeric) || !name.chars().all(plain) {
        return Err("property.bad_name");
    }
    if names.iter().any(|n| n == name) {
        return Err("property.exists");
    }
    let end = if text.split('\n').next().is_some_and(|l| l.ends_with('\r')) {
        "\r\n"
    } else {
        "\n"
    };
    let line = if value.is_empty() {
        format!("{name}:{end}")
    } else {
        format!("{name}: {value}{end}")
    };
    let mut at = 0;
    for (i, row) in text.split_inclusive('\n').enumerate() {
        let body = row.trim_end();
        if i == 0 && body != "---" {
            break;
        }
        if i > 0 && (body == "---" || body == "...") {
            return Ok((at, line));
        }
        at += row.len();
    }
    Ok((0, format!("---{end}{line}---{end}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_shown_without_their_yaml() {
        for (raw, text) in [
            ("[demo, tests]", "demo, tests"),
            ("[\"a, b\", c]", "\"a, b\", c"),
            ("\"A title\"", "A title"),
            ("'it''s'", "'it''s'"),
            ("\n  - one\n  - \"two\"", "one, two"),
            ("\n- one\n- two", "one, two"),
            ("2026-12-22", "2026-12-22"),
            ("|\n  first\n  second", "| first second"),
            ("", ""),
        ] {
            assert_eq!(shown(raw), text, "{raw:?}");
        }
    }

    #[test]
    fn a_block_list_is_edited_as_a_list_on_one_line() {
        assert_eq!(one_line("plain").as_deref(), Some("plain"));
        assert_eq!(one_line("\n  - a\n  - b c").as_deref(), Some("[a, b c]"));
        assert_eq!(
            one_line("\n- a, b\n- \"c, d\"").as_deref(),
            Some("[\"a, b\", \"c, d\"]")
        );
        for nested in [
            "\n  - name: x",
            "\n  key: value",
            "|\n  text",
            "\n  - a # why",
        ] {
            assert_eq!(one_line(nested), None, "{nested:?}");
        }
    }

    #[test]
    fn a_property_is_added_before_the_closing_fence() {
        let names = vec!["title".to_string()];
        let put = |text: &str, typed: &str| {
            addition(text, &names, typed).map(|(at, line)| {
                let mut out = text.to_string();
                out.insert_str(at, &line);
                out
            })
        };
        assert_eq!(
            put("---\ntitle: A\n---\nBody\n", " status :  draft ").unwrap(),
            "---\ntitle: A\nstatus: draft\n---\nBody\n"
        );
        assert_eq!(
            put("---\r\ntitle: A\r\n---\r\n", "due").unwrap(),
            "---\r\ntitle: A\r\ndue:\r\n---\r\n"
        );
        assert_eq!(put("Body\n", "a: 1").unwrap(), "---\na: 1\n---\nBody\n");
        assert_eq!(
            put("---\nno closing fence\n", "a: 1").unwrap(),
            "---\na: 1\n---\n---\nno closing fence\n"
        );
        assert_eq!(put("", "title: B"), Err("property.exists"));
        for bad in ["", ": x", "- a: b", "# a: b", "[x]: y", "\"q\": z"] {
            assert_eq!(put("", bad), Err("property.bad_name"), "{bad:?}");
        }
    }
}
