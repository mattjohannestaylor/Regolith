//! draw.io style strings: ordered `key=value` pairs and bare shape/style tokens.
//!
//! The raw string is authoritative. Token order, unknown keys, bare tokens, whitespace and
//! duplicate keys are preserved; property edits rewrite only the one token they name.
//!
//! licence: AGPL-3.0-or-later (D102, D369).

use std::ops::Range;

use crate::limits::MAX_STYLE_BYTES;

/// One semicolon-separated token of a style.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StyleToken {
    Bare(String),
    KeyValue { key: String, value: String },
}

impl StyleToken {
    pub fn key(&self) -> Option<&str> {
        match self {
            StyleToken::KeyValue { key, .. } => Some(key),
            StyleToken::Bare(_) => None,
        }
    }

    pub fn value(&self) -> Option<&str> {
        match self {
            StyleToken::KeyValue { value, .. } => Some(value),
            StyleToken::Bare(_) => None,
        }
    }
}

/// The raw style string plus its parsed ordered tokens.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StyleString {
    raw: String,
    tokens: Vec<StyleToken>,
}

impl StyleString {
    /// Parse a style string, preserving the exact raw text.
    pub fn parse(raw: &str) -> Self {
        let mut tokens = Vec::new();
        for token in tokenize(raw) {
            if let Some(parsed) = parse_token(&token.1) {
                tokens.push(parsed);
            }
        }
        StyleString {
            raw: raw.to_string(),
            tokens,
        }
    }

    /// Build a style from raw text, checking the size limit.
    pub fn from_raw(raw: &str) -> Result<Self, String> {
        if raw.len() > MAX_STYLE_BYTES {
            return Err(format!("style is larger than {MAX_STYLE_BYTES} bytes"));
        }
        Ok(Self::parse(raw))
    }

    pub fn raw(&self) -> &str {
        &self.raw
    }

    pub fn tokens(&self) -> &[StyleToken] {
        &self.tokens
    }

    pub fn is_empty(&self) -> bool {
        self.raw.trim().is_empty()
    }

    /// Value of a key; the last occurrence wins, matching a JavaScript style map.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.tokens.iter().rev().find_map(|token| match token {
            StyleToken::KeyValue { key: k, value } if k == key => Some(value.as_str()),
            _ => None,
        })
    }

    pub fn has(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// Numeric style value with the finite safety guard.
    pub fn number(&self, key: &str, default: f64) -> f64 {
        self.get(key)
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|n| n.is_finite() && n.abs() < 1e7)
            .unwrap_or(default)
    }

    /// True for `key=1` (or `key=true`).
    pub fn is_on(&self, key: &str) -> bool {
        matches!(self.get(key), Some("1" | "true"))
    }

    /// True for `key=0` (or `key=false`).
    pub fn is_off(&self, key: &str) -> bool {
        matches!(self.get(key), Some("0" | "false"))
    }

    /// First bare token, if any.
    pub fn bare(&self) -> Option<&str> {
        self.tokens.iter().find_map(|token| match token {
            StyleToken::Bare(name) => Some(name.as_str()),
            _ => None,
        })
    }

    /// The shape name: `shape=...` if present, otherwise the first bare token.
    pub fn shape_name(&self) -> Option<&str> {
        if let Some(shape) = self.get("shape") {
            return Some(shape);
        }
        self.bare()
    }

    /// Set `key` to `value`, replacing the matching token in place or appending a new token.
    pub fn set(&mut self, key: &str, value: &str) {
        let replacement = format!("{key}={value}");
        if let Some((span, _)) = tokenize(&self.raw).into_iter().find(|(_, token)| {
            parse_token(token).is_some_and(|t| t.key().is_some_and(|k| k == key))
        }) {
            self.raw.replace_range(span, &replacement);
        } else if self.raw.is_empty() {
            self.raw = replacement;
        } else if self.raw.ends_with(';') {
            self.raw.push_str(&replacement);
        } else {
            self.raw.push(';');
            self.raw.push_str(&replacement);
        }
        self.reparse();
    }

    /// Remove every token named `key`. Other tokens stay in order.
    pub fn remove(&mut self, key: &str) {
        let ranges = tokenize(&self.raw);
        let mut kept: Vec<String> = Vec::new();
        for (_, token) in &ranges {
            match parse_token(token) {
                Some(StyleToken::KeyValue { key: k, .. }) if k == key => continue,
                _ => kept.push(token.clone()),
            }
        }
        let trailing = self.raw.trim_end().ends_with(';');
        self.raw = kept.join(";");
        if trailing && !self.raw.is_empty() {
            self.raw.push(';');
        }
        self.reparse();
    }

    /// Replace the shape-defining token and leave unrelated bare classes and keys untouched.
    pub fn set_shape(&mut self, shape: &str) {
        if self.has("shape") {
            self.set("shape", shape);
            return;
        }
        if let Some((span, _)) = tokenize(&self.raw)
            .into_iter()
            .find(|(_, token)| parse_token(token).is_some_and(|t| matches!(t, StyleToken::Bare(_))))
        {
            self.raw.replace_range(span, shape);
            self.reparse();
            return;
        }
        if self.raw.is_empty() {
            self.raw = format!("{shape};");
        } else {
            self.raw = format!("{shape};{}", self.raw);
        }
        self.reparse();
    }

    /// Replace the entire style with user-supplied raw text.
    pub fn set_raw(&mut self, raw: &str) {
        self.raw = raw.to_string();
        self.reparse();
    }

    fn reparse(&mut self) {
        self.tokens.clear();
        for (_, token) in tokenize(&self.raw) {
            if let Some(parsed) = parse_token(&token) {
                self.tokens.push(parsed);
            }
        }
    }
}

/// Split raw style text into `(content_byte_range, content)` tokens, respecting quotes,
/// brackets, parentheses and common `data:` URI semicolons.
fn tokenize(raw: &str) -> Vec<(Range<usize>, String)> {
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let bytes = raw.as_bytes();
    let mut start = 0usize;
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut brace = 0i32;
    let mut quote: Option<u8> = None;
    let mut i = 0usize;
    let mut in_data_uri = false;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q && (i == 0 || bytes[i - 1] != b'\\') {
                quote = None;
            }
            i += 1;
            continue;
        }
        match b {
            b'\'' | b'"' => quote = Some(b),
            b'(' => paren += 1,
            b')' => paren -= 1,
            b'[' => bracket += 1,
            b']' => bracket -= 1,
            b'{' => brace += 1,
            b'}' => brace -= 1,
            b'=' if paren == 0 && bracket == 0 && brace == 0 => {
                let key = raw[start..i].trim();
                if !key.is_empty() {
                    let rest = &raw[i + 1..];
                    if rest.trim_start().starts_with("data:") {
                        in_data_uri = true;
                    }
                }
            }
            b';' if paren <= 0 && bracket <= 0 && brace <= 0 => {
                if in_data_uri && !data_uri_boundary(raw, i) {
                    i += 1;
                    continue;
                }
                spans.push((start, i));
                start = i + 1;
                in_data_uri = false;
            }
            _ => {}
        }
        i += 1;
    }
    if start <= raw.len() {
        spans.push((start, raw.len()));
    }
    let mut out = Vec::new();
    for (s, e) in spans {
        let slice = &raw[s..e];
        let leading = slice.len() - slice.trim_start().len();
        let trimmed = slice.trim();
        if trimmed.is_empty() {
            continue;
        }
        let ts = s + leading;
        let te = ts + trimmed.len();
        out.push((ts..te, trimmed.to_string()));
    }
    out
}

/// Decide whether a `;` inside a `data:` value begins the next token. draw.io writes
/// `image=data:image/png,...;` at the end of a style; a following `key=value` starts a token.
fn data_uri_boundary(raw: &str, semicolon: usize) -> bool {
    let tail = &raw[semicolon + 1..];
    let next = tail.split(';').next().unwrap_or("");
    let trimmed = next.trim();
    if trimmed.is_empty() {
        return true;
    }
    if let Some((key, _)) = trimmed.split_once('=') {
        let key = key.trim();
        return !key.is_empty()
            && key.len() <= 40
            && key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    }
    // Bare tokens such as a trailing shape name.
    trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_')
        && matches!(trimmed.len(), 1..=24)
        && !trimmed.chars().all(|c| c.is_ascii_alphanumeric())
}

fn parse_token(text: &str) -> Option<StyleToken> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if let Some((key, value)) = text.split_once('=') {
        let key = key.trim();
        if !key.is_empty()
            && key
                .chars()
                .all(|c| !c.is_whitespace() && c != ';' && c != '=')
        {
            return Some(StyleToken::KeyValue {
                key: key.to_string(),
                value: value.trim().to_string(),
            });
        }
    }
    Some(StyleToken::Bare(text.to_string()))
}

/// Parse a style string into tokens without retaining the raw string.
pub fn parse_style(raw: &str) -> Vec<StyleToken> {
    tokenize(raw)
        .into_iter()
        .filter_map(|(_, token)| parse_token(&token))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_order_unknown_keys_bare_names_and_raw_text() {
        let mut style = StyleString::parse("rounded=1;whiteSpace=wrap;html=1;ellipse;custom=x;");
        assert_eq!(style.shape_name(), Some("ellipse"));
        assert_eq!(style.get("custom"), Some("x"));
        style.set("fillColor", "#ff0000");
        assert_eq!(
            style.raw(),
            "rounded=1;whiteSpace=wrap;html=1;ellipse;custom=x;fillColor=#ff0000"
        );
        style.set("rounded", "0");
        assert_eq!(
            style.raw(),
            "rounded=0;whiteSpace=wrap;html=1;ellipse;custom=x;fillColor=#ff0000"
        );
        style.set_shape("rhombus");
        assert_eq!(
            style.raw(),
            "rounded=0;whiteSpace=wrap;html=1;rhombus;custom=x;fillColor=#ff0000"
        );
        style.remove("custom");
        assert_eq!(
            style.raw(),
            "rounded=0;whiteSpace=wrap;html=1;rhombus;fillColor=#ff0000"
        );
    }

    #[test]
    fn data_uri_semicolons_duplicate_keys_and_brackets_survive() {
        let style =
            StyleString::parse("shape=image;image=data:image/png;base64,AAAA;verticalAlign=top");
        assert_eq!(style.get("image"), Some("data:image/png;base64,AAAA"));
        assert_eq!(style.get("verticalAlign"), Some("top"));
        let style = StyleString::parse("points=[[1,2],[3,4]];perimeter=rhombusPerimeter;");
        assert_eq!(style.get("points"), Some("[[1,2],[3,4]]"));
        assert_eq!(style.get("perimeter"), Some("rhombusPerimeter"));
        let dup = StyleString::parse("a=1;a=2");
        assert_eq!(dup.get("a"), Some("2"));
    }

    #[test]
    fn raw_style_round_trips_verbatim() {
        let raw = " rounded=1 ; a=b;q=\"x;y\"; shape=mxgraph.aws4.lambda; ";
        let style = StyleString::parse(raw);
        assert_eq!(style.raw(), raw);
        assert_eq!(style.get("q"), Some("\"x;y\""));
        assert_eq!(style.shape_name(), Some("mxgraph.aws4.lambda"));
    }
}
