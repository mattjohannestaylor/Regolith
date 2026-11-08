//! Shared helpers of the block renderers: the error every block reports (REQ-BLK-12), key
//! suggestions, XML escaping and number formatting. Pure functions; no I/O (P12).

use std::fmt;

use regolith_markdown_syntax::{Yaml, YamlEntry, YamlError, YamlValue};

/// Source limits (REQ-BLK-6).
pub const LIMIT_SMALL_BYTES: usize = 16 * 1024;
/// Source limit of `rg-html`.
pub const LIMIT_HTML_BYTES: usize = 64 * 1024;
/// Nesting depth limit of HTML and SVG.
pub const LIMIT_DEPTH: usize = 32;
/// Element limit of HTML (and SVG).
pub const LIMIT_ELEMENTS: usize = 2_000;
/// Data point limit of a chart.
pub const LIMIT_POINTS: usize = 5_000;

/// Why a block cannot be drawn, and where in its source (REQ-BLK-12). Lines and columns are from
/// 1, relative to the block's source; `0` means the error is about the block as a whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockError {
    /// Line in the block source, from 1, or 0 when the whole block is meant.
    pub line: u32,
    /// Column in the block source, from 1, or 0 when the whole block is meant.
    pub col: u32,
    /// A short, stable message.
    pub message: String,
}

impl BlockError {
    /// An error at a position.
    pub fn new(line: u32, col: u32, message: impl Into<String>) -> Self {
        BlockError {
            line,
            col,
            message: message.into(),
        }
    }

    /// An error about the whole block.
    pub fn whole(message: impl Into<String>) -> Self {
        BlockError {
            line: 0,
            col: 0,
            message: message.into(),
        }
    }

    /// An error at the start of a YAML value.
    pub fn at(value: &Yaml, message: impl Into<String>) -> Self {
        BlockError {
            line: value.line,
            col: value.col,
            message: message.into(),
        }
    }

    /// An error at a YAML key.
    pub fn at_key(entry: &YamlEntry, message: impl Into<String>) -> Self {
        BlockError {
            line: entry.line,
            col: entry.col,
            message: message.into(),
        }
    }
}

impl fmt::Display for BlockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            write!(f, "{}", self.message)
        } else {
            write!(
                f,
                "line {}, column {}: {}",
                self.line, self.col, self.message
            )
        }
    }
}

impl std::error::Error for BlockError {}

impl From<YamlError> for BlockError {
    fn from(e: YamlError) -> Self {
        BlockError {
            line: e.line,
            col: e.col,
            message: e.message,
        }
    }
}

/// Edit distance between two strings, by characters.
pub fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(ca != cb);
            cur.push(sub.min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// The known word closest to `word`, if one is near enough to be a likely typo.
pub fn closest<'a>(word: &str, known: &[&'a str]) -> Option<&'a str> {
    let folded = word.to_lowercase();
    if folded.chars().count() < 3 {
        return None; // two letters are too few to guess from
    }
    let limit = (folded.chars().count() / 3).max(2);
    // A near spelling, or the start of a known word (`prio` for `priority`), or a known word
    // with something added (`dueDate` for `due`).
    let related = |k: &str| {
        folded.chars().count() >= 3
            && (k.starts_with(folded.as_str()) || (k.chars().count() >= 3 && folded.starts_with(k)))
    };
    known
        .iter()
        .map(|k| (edit_distance(&folded, k), *k))
        .filter(|(d, k)| *d <= limit || related(*k))
        .min_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(b.1)))
        .map(|(_, k)| k)
}

/// The error for a key that is not known, naming the closest known key (REQ-QRY-1).
pub fn unknown_key(entry: &YamlEntry, known: &[&str]) -> BlockError {
    match closest(&entry.key, known) {
        Some(k) => BlockError::at_key(
            entry,
            format!("unknown key `{}`; did you mean `{k}`?", entry.key),
        ),
        None => BlockError::at_key(
            entry,
            format!(
                "unknown key `{}`; the keys are {}",
                entry.key,
                known.join(", ")
            ),
        ),
    }
}

/// A scalar read as text: text as it is, numbers and booleans as written normally.
pub fn scalar_text(v: &Yaml) -> Option<String> {
    match &v.value {
        YamlValue::Str(s) => Some(s.clone()),
        YamlValue::Int(i) => Some(i.to_string()),
        YamlValue::Float(f) => Some(trim_number(*f, 6)),
        YamlValue::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// A number, or an error at the value.
pub fn number(v: &Yaml, what: &str) -> Result<f64, BlockError> {
    v.as_f64()
        .ok_or_else(|| BlockError::at(v, format!("{what} must be a number, not {}", v.kind_name())))
}

/// Escape text for an XML text node or a double-quoted attribute.
pub fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if (c as u32) < 0x20 && c != '\n' && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

/// `v` with exactly `decimals` decimals; never `-0`.
pub fn fixed(v: f64, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    if s.starts_with('-') && s[1..].bytes().all(|b| b == b'0' || b == b'.') {
        s[1..].to_string()
    } else {
        s
    }
}

/// `v` with at most `decimals` decimals, trailing zeros removed.
pub fn trim_number(v: f64, decimals: usize) -> String {
    let s = fixed(v, decimals);
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

/// A coordinate for SVG output: two decimals at most.
pub fn coord(v: f64) -> String {
    trim_number(v, 2)
}

/// Digits grouped by thousands with a comma (US, UK and Canadian English, D58). A sign and a
/// decimal part are kept.
pub fn group_thousands(number: &str) -> String {
    let (sign, rest) = match number.strip_prefix('-') {
        Some(r) => ("-", r),
        None => ("", number),
    };
    let (int, frac) = match rest.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (rest, None),
    };
    let mut out = String::from(sign);
    let n = int.len();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (n - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if let Some(f) = frac {
        out.push('.');
        out.push_str(f);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_distance_counts_single_character_changes() {
        assert_eq!(edit_distance("", ""), 0);
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        assert_eq!(edit_distance("where", "where"), 0);
        assert_eq!(edit_distance("wher", "where"), 1);
    }

    #[test]
    fn the_closest_known_word_is_offered_only_when_it_is_near() {
        let keys = ["from", "where", "sort", "group", "limit"];
        assert_eq!(closest("wher", &keys), Some("where"));
        assert_eq!(closest("Sortt", &keys), Some("sort"));
        assert_eq!(closest("zzzzzz", &keys), None);
        assert_eq!(closest("lim", &keys), Some("limit"));
        assert_eq!(closest("sorting", &keys), Some("sort"));
        assert_eq!(
            closest("so", &keys),
            None,
            "two letters are too few to guess from"
        );
    }

    #[test]
    fn numbers_format_without_negative_zero_or_trailing_zeros() {
        assert_eq!(fixed(-0.0, 2), "0.00");
        assert_eq!(fixed(-0.001, 2), "0.00");
        assert_eq!(trim_number(1.500, 3), "1.5");
        assert_eq!(trim_number(2.0, 3), "2");
        assert_eq!(coord(12.3456), "12.35");
        assert_eq!(coord(-0.004), "0");
    }

    #[test]
    fn thousands_are_grouped_with_commas() {
        assert_eq!(group_thousands("0"), "0");
        assert_eq!(group_thousands("999"), "999");
        assert_eq!(group_thousands("1000"), "1,000");
        assert_eq!(group_thousands("-1234567.25"), "-1,234,567.25");
    }

    #[test]
    fn xml_escape_covers_the_five_characters_and_drops_control_characters() {
        assert_eq!(
            xml_escape("<a href=\"x\">&'</a>"),
            "&lt;a href=&quot;x&quot;&gt;&amp;&#39;&lt;/a&gt;"
        );
        assert_eq!(xml_escape("a\u{1}b"), "ab");
    }
}
