//! The strict YAML subset used by `rg-chart` and `rg-query` blocks (6.18.6, REQ-BLK-11, D71).
//!
//! Supported: block mappings and sequences by indentation with spaces, flow `[a, b]` and `{k: v}`
//! on one line, plain, single-quoted and double-quoted scalars, `#` comments. Scalars are string,
//! integer, float, `true`, `false` and `null` or `~`; everything else is a string (`yes` and `no`
//! are strings). Dates are strings, read by the field that expects a date.
//!
//! Rejected with a line and column: anchors, aliases, tags, merge keys, block scalars (`|`, `>`),
//! multiple documents, tab indentation, duplicate keys, nesting deeper than [`YAML_MAX_DEPTH`],
//! input larger than [`YAML_MAX_BYTES`], control characters, numbers out of range.
//!
//! The parser never panics and does a bounded amount of work: the input is at most 16 KB and every
//! line is visited a constant number of times. Lines and columns are 1-based; a column counts
//! characters, not bytes.

use std::fmt;

/// Largest accepted source, in bytes (REQ-BLK-6, REQ-BLK-11).
pub const YAML_MAX_BYTES: usize = 16 * 1024;
/// Deepest accepted nesting of block and flow collections (REQ-BLK-11).
pub const YAML_MAX_DEPTH: usize = 8;

/// A parsed value with the position where it starts.
#[derive(Clone, Debug, PartialEq)]
pub struct Yaml {
    /// The value.
    pub value: YamlValue,
    /// Line where the value starts, from 1.
    pub line: u32,
    /// Column where the value starts, from 1.
    pub col: u32,
}

/// The kinds of value of the subset.
#[derive(Clone, Debug, PartialEq)]
pub enum YamlValue {
    /// `null`, `~` or an empty value.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// An integer that fits `i64`.
    Int(i64),
    /// A finite floating-point number.
    Float(f64),
    /// Any other scalar, quoted or plain.
    Str(String),
    /// A sequence.
    Seq(Vec<Yaml>),
    /// A mapping, in source order, with unique keys.
    Map(Vec<YamlEntry>),
}

/// One `key: value` pair of a mapping.
#[derive(Clone, Debug, PartialEq)]
pub struct YamlEntry {
    /// The key, as text.
    pub key: String,
    /// Line of the key, from 1.
    pub line: u32,
    /// Column of the key, from 1.
    pub col: u32,
    /// The value.
    pub value: Yaml,
}

/// Why a source was refused, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct YamlError {
    /// Line, from 1.
    pub line: u32,
    /// Column, from 1.
    pub col: u32,
    /// A short, stable message.
    pub message: String,
}

impl fmt::Display for YamlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "line {}, column {}: {}",
            self.line, self.col, self.message
        )
    }
}

impl std::error::Error for YamlError {}

impl Yaml {
    /// A short name of the value's kind, for messages: `text`, `number`, `list`, `mapping`, ...
    pub fn kind_name(&self) -> &'static str {
        match self.value {
            YamlValue::Null => "empty value",
            YamlValue::Bool(_) => "true or false",
            YamlValue::Int(_) | YamlValue::Float(_) => "number",
            YamlValue::Str(_) => "text",
            YamlValue::Seq(_) => "list",
            YamlValue::Map(_) => "mapping",
        }
    }

    /// Whether this is `null`.
    pub fn is_null(&self) -> bool {
        matches!(self.value, YamlValue::Null)
    }

    /// The text of a string scalar.
    pub fn as_str(&self) -> Option<&str> {
        match &self.value {
            YamlValue::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The value of a boolean scalar.
    pub fn as_bool(&self) -> Option<bool> {
        match self.value {
            YamlValue::Bool(b) => Some(b),
            _ => None,
        }
    }

    /// The value of an integer scalar.
    pub fn as_i64(&self) -> Option<i64> {
        match self.value {
            YamlValue::Int(i) => Some(i),
            _ => None,
        }
    }

    /// The value of a number scalar; an integer is widened.
    pub fn as_f64(&self) -> Option<f64> {
        match self.value {
            YamlValue::Int(i) => Some(i as f64),
            YamlValue::Float(f) => Some(f),
            _ => None,
        }
    }

    /// The items of a sequence.
    pub fn as_seq(&self) -> Option<&[Yaml]> {
        match &self.value {
            YamlValue::Seq(v) => Some(v),
            _ => None,
        }
    }

    /// The entries of a mapping.
    pub fn as_map(&self) -> Option<&[YamlEntry]> {
        match &self.value {
            YamlValue::Map(v) => Some(v),
            _ => None,
        }
    }

    /// The value for `key` in a mapping.
    pub fn get(&self, key: &str) -> Option<&Yaml> {
        self.as_map()?
            .iter()
            .find(|e| e.key == key)
            .map(|e| &e.value)
    }
}

/// Parse a block's YAML. An empty or comment-only source is `null`.
pub fn parse_yaml(text: &str) -> Result<Yaml, YamlError> {
    if text.len() > YAML_MAX_BYTES {
        return Err(err(1, 1, "the block is larger than 16 KB"));
    }
    let lines = preprocess(text)?;
    if lines.is_empty() {
        return Ok(Yaml {
            value: YamlValue::Null,
            line: 1,
            col: 1,
        });
    }
    let mut p = Parser { lines, pos: 0 };
    let first_indent = p.lines[0].indent;
    let value = p.parse_block(first_indent, 1)?;
    if p.pos < p.lines.len() {
        let l = &p.lines[p.pos];
        return Err(err(
            l.no,
            l.indent as u32 + 1,
            "unexpected indentation or content",
        ));
    }
    Ok(value)
}

fn err(line: u32, col: u32, message: &str) -> YamlError {
    YamlError {
        line,
        col,
        message: message.to_string(),
    }
}

#[derive(Clone, Debug)]
struct Line {
    no: u32,
    /// Leading spaces.
    indent: usize,
    /// Content after the indent, comment removed, trailing space removed. Never empty.
    text: String,
}

/// Cut a trailing comment: a `#` at the start or after white space, outside quotes.
fn strip_comment(s: &str) -> &str {
    let chars: Vec<(usize, char)> = s.char_indices().collect();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut i = 0;
    while i < chars.len() {
        let (at, c) = chars[i];
        let token_start = match i.checked_sub(1).map(|k| chars[k].1) {
            None => true,
            Some(p) => p.is_whitespace() || p == '[' || p == '{' || p == ',',
        };
        if in_double {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_double = false;
            }
        } else if in_single {
            if c == '\'' {
                if chars.get(i + 1).is_some_and(|n| n.1 == '\'') {
                    i += 1; // an escaped quote ('')
                } else {
                    in_single = false;
                }
            }
        } else if c == '"' && token_start {
            in_double = true;
        } else if c == '\'' && token_start {
            in_single = true;
        } else if c == '#' && token_start {
            return s[..at].trim_end();
        }
        i += 1;
    }
    s.trim_end()
}

fn preprocess(text: &str) -> Result<Vec<Line>, YamlError> {
    let mut out = Vec::new();
    for (i, raw) in text.split('\n').enumerate() {
        let no = i as u32 + 1;
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        for (ci, c) in raw.chars().enumerate() {
            if (c < ' ' && c != '\t') || c == '\u{7f}' {
                return Err(err(no, ci as u32 + 1, "control characters are not allowed"));
            }
        }
        let indent = raw.bytes().take_while(|&b| b == b' ').count();
        let rest = &raw[indent..];
        if rest.starts_with('\t') {
            return Err(err(
                no,
                indent as u32 + 1,
                "tabs are not allowed for indentation",
            ));
        }
        let content = strip_comment(rest);
        if content.is_empty() {
            continue;
        }
        if content == "---" || content.starts_with("--- ") || content == "..." {
            return Err(err(
                no,
                indent as u32 + 1,
                "document markers and multiple documents are not supported",
            ));
        }
        out.push(Line {
            no,
            indent,
            text: content.to_string(),
        });
    }
    Ok(out)
}

fn is_seq_item(text: &str) -> bool {
    text == "-" || text.starts_with("- ")
}

/// What follows the first character of a value tells whether it uses a feature outside the subset.
fn unsupported_indicator(c: char) -> Option<&'static str> {
    match c {
        '&' => Some("anchors are not supported"),
        '*' => Some("aliases are not supported"),
        '!' => Some("tags are not supported"),
        '|' | '>' => Some("block scalars are not supported; use a quoted string"),
        '%' | '@' | '`' => Some("this character cannot start a value; quote the text"),
        _ => None,
    }
}

struct KeySplit {
    key: String,
    /// Char index in the line text where the value starts (after the colon and spaces).
    value_at: usize,
}

/// If `text` is `key: ...` or `key:`, split it. `Ok(None)` means it is not a mapping line.
fn split_key(text: &str, no: u32, col0: usize) -> Result<Option<KeySplit>, YamlError> {
    let chars: Vec<char> = text.chars().collect();
    let first = match chars.first() {
        Some(&c) => c,
        None => return Ok(None),
    };
    if first == '[' || first == '{' {
        return Ok(None);
    }
    let (key, after) = if first == '"' || first == '\'' {
        match parse_quoted(&chars, 0) {
            Ok((s, end)) => {
                let mut j = end;
                while j < chars.len() && chars[j] == ' ' {
                    j += 1;
                }
                if j < chars.len()
                    && chars[j] == ':'
                    && (j + 1 == chars.len() || chars[j + 1] == ' ')
                {
                    (s, j + 1)
                } else {
                    return Ok(None);
                }
            }
            Err((at, msg)) => return Err(err(no, (col0 + at) as u32 + 1, &msg)),
        }
    } else {
        let found = (0..chars.len())
            .find(|&j| chars[j] == ':' && (j + 1 == chars.len() || chars[j + 1] == ' '));
        match found {
            None => return Ok(None),
            Some(j) => {
                let key: String = chars[..j].iter().collect::<String>().trim_end().to_string();
                if key.is_empty() {
                    return Err(err(
                        no,
                        col0 as u32 + 1,
                        "a key is missing before the colon",
                    ));
                }
                if let Some(msg) = unsupported_indicator(first) {
                    return Err(err(no, col0 as u32 + 1, msg));
                }
                (key, j + 1)
            }
        }
    };
    if key == "<<" {
        return Err(err(no, col0 as u32 + 1, "merge keys are not supported"));
    }
    let mut value_at = after;
    while value_at < chars.len() && chars[value_at] == ' ' {
        value_at += 1;
    }
    Ok(Some(KeySplit { key, value_at }))
}

/// Parse a quoted scalar that starts at `chars[start]`. Returns the text and the index after the
/// closing quote. On failure, the char index of the problem and a message.
fn parse_quoted(chars: &[char], start: usize) -> Result<(String, usize), (usize, String)> {
    let quote = chars[start];
    let mut out = String::new();
    let mut i = start + 1;
    if quote == '\'' {
        while i < chars.len() {
            if chars[i] == '\'' {
                if i + 1 < chars.len() && chars[i + 1] == '\'' {
                    out.push('\'');
                    i += 2;
                    continue;
                }
                return Ok((out, i + 1));
            }
            out.push(chars[i]);
            i += 1;
        }
        return Err((start, "unterminated quoted string".to_string()));
    }
    while i < chars.len() {
        let c = chars[i];
        if c == '"' {
            return Ok((out, i + 1));
        }
        if c == '\\' {
            let Some(&n) = chars.get(i + 1) else {
                return Err((i, "unterminated quoted string".to_string()));
            };
            match n {
                '\\' => out.push('\\'),
                '"' => out.push('"'),
                '/' => out.push('/'),
                'n' => out.push('\n'),
                't' => out.push('\t'),
                'r' => out.push('\r'),
                '0' => out.push('\0'),
                'u' => {
                    let mut v: u32 = 0;
                    for k in 0..4 {
                        let d = chars.get(i + 2 + k).and_then(|c| c.to_digit(16));
                        match d {
                            Some(d) => v = v * 16 + d,
                            None => {
                                return Err((i, "a \\u escape needs four hex digits".to_string()));
                            }
                        }
                    }
                    match char::from_u32(v) {
                        Some(ch) => out.push(ch),
                        None => return Err((i, "this \\u escape is not a character".to_string())),
                    }
                    i += 4;
                }
                _ => return Err((i, "unknown escape in a double-quoted string".to_string())),
            }
            i += 2;
            continue;
        }
        out.push(c);
        i += 1;
    }
    Err((start, "unterminated quoted string".to_string()))
}

fn is_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Resolve a plain scalar to its typed value.
fn resolve_plain(s: &str, line: u32, col: u32) -> Result<YamlValue, YamlError> {
    match s {
        "null" | "~" => return Ok(YamlValue::Null),
        "true" => return Ok(YamlValue::Bool(true)),
        "false" => return Ok(YamlValue::Bool(false)),
        _ => {}
    }
    let body = s.strip_prefix('-').unwrap_or(s);
    if is_digits(body) {
        return match s.parse::<i64>() {
            Ok(i) => Ok(YamlValue::Int(i)),
            Err(_) => Err(err(line, col, "the number is too large")),
        };
    }
    // Float: digits '.' digits [exponent] or digits exponent.
    let (mantissa, exponent) = match body.find(['e', 'E']) {
        Some(i) => (&body[..i], Some(&body[i + 1..])),
        None => (body, None),
    };
    let mant_ok = match mantissa.split_once('.') {
        Some((a, b)) => is_digits(a) && is_digits(b),
        None => is_digits(mantissa) && exponent.is_some(),
    };
    let exp_ok = match exponent {
        None => true,
        Some(e) => is_digits(e.strip_prefix(['+', '-']).unwrap_or(e)),
    };
    if mant_ok && exp_ok {
        return match s.parse::<f64>() {
            Ok(f) if f.is_finite() => Ok(YamlValue::Float(f)),
            _ => Err(err(line, col, "the number is out of range")),
        };
    }
    Ok(YamlValue::Str(s.to_string()))
}

struct Parser {
    lines: Vec<Line>,
    pos: usize,
}

impl Parser {
    fn parse_block(&mut self, indent: usize, depth: usize) -> Result<Yaml, YamlError> {
        let (no, text) = {
            let l = &self.lines[self.pos];
            (l.no, l.text.clone())
        };
        if depth > YAML_MAX_DEPTH {
            return Err(err(
                no,
                indent as u32 + 1,
                "nesting is deeper than 8 levels",
            ));
        }
        if is_seq_item(&text) {
            return self.parse_seq(indent, depth);
        }
        if split_key(&text, no, indent)?.is_some() {
            return self.parse_map(indent, depth);
        }
        let value = parse_inline(&text, no, indent, depth)?;
        self.pos += 1;
        Ok(value)
    }

    fn parse_seq(&mut self, indent: usize, depth: usize) -> Result<Yaml, YamlError> {
        let first = &self.lines[self.pos];
        let (start_line, start_col) = (first.no, indent as u32 + 1);
        let mut items = Vec::new();
        while self.pos < self.lines.len() {
            let (no, line_indent, text) = {
                let l = &self.lines[self.pos];
                (l.no, l.indent, l.text.clone())
            };
            if line_indent != indent || !is_seq_item(&text) {
                break;
            }
            let after = &text[1..];
            let rest = after.trim_start();
            let offset = 1 + (after.len() - rest.len());
            if rest.is_empty() {
                self.pos += 1;
                if self.pos < self.lines.len() && self.lines[self.pos].indent > indent {
                    let child_indent = self.lines[self.pos].indent;
                    items.push(self.parse_block(child_indent, depth + 1)?);
                } else {
                    items.push(Yaml {
                        value: YamlValue::Null,
                        line: no,
                        col: indent as u32 + 1,
                    });
                }
                continue;
            }
            let nested = is_seq_item(rest) || split_key(rest, no, indent + offset)?.is_some();
            if nested {
                self.lines[self.pos] = Line {
                    no,
                    indent: indent + offset,
                    text: rest.to_string(),
                };
                items.push(self.parse_block(indent + offset, depth + 1)?);
            } else {
                items.push(parse_inline(rest, no, indent + offset, depth + 1)?);
                self.pos += 1;
            }
        }
        if self.pos < self.lines.len() && self.lines[self.pos].indent > indent {
            let l = &self.lines[self.pos];
            return Err(err(l.no, l.indent as u32 + 1, "unexpected indentation"));
        }
        Ok(Yaml {
            value: YamlValue::Seq(items),
            line: start_line,
            col: start_col,
        })
    }

    fn parse_map(&mut self, indent: usize, depth: usize) -> Result<Yaml, YamlError> {
        let first = &self.lines[self.pos];
        let (start_line, start_col) = (first.no, indent as u32 + 1);
        let mut entries: Vec<YamlEntry> = Vec::new();
        while self.pos < self.lines.len() {
            let (no, line_indent, text) = {
                let l = &self.lines[self.pos];
                (l.no, l.indent, l.text.clone())
            };
            if line_indent != indent {
                break;
            }
            let Some(split) = split_key(&text, no, indent)? else {
                if is_seq_item(&text) || entries.is_empty() {
                    break;
                }
                return Err(err(no, indent as u32 + 1, "expected `key: value`"));
            };
            if entries.iter().any(|e| e.key == split.key) {
                return Err(err(
                    no,
                    indent as u32 + 1,
                    &format!("duplicate key `{}`", split.key),
                ));
            }
            let value_text: String = text.chars().skip(split.value_at).collect();
            let value = if value_text.is_empty() {
                self.pos += 1;
                let next = self
                    .lines
                    .get(self.pos)
                    .map(|l| (l.indent, is_seq_item(&l.text)));
                match next {
                    Some((ni, _)) if ni > indent => self.parse_block(ni, depth + 1)?,
                    Some((ni, true)) if ni == indent => self.parse_block(ni, depth + 1)?,
                    _ => Yaml {
                        value: YamlValue::Null,
                        line: no,
                        col: (indent + split.value_at) as u32 + 1,
                    },
                }
            } else {
                let v = parse_inline(&value_text, no, indent + split.value_at, depth + 1)?;
                self.pos += 1;
                v
            };
            entries.push(YamlEntry {
                key: split.key,
                line: no,
                col: indent as u32 + 1,
                value,
            });
        }
        if self.pos < self.lines.len() && self.lines[self.pos].indent > indent {
            let l = &self.lines[self.pos];
            return Err(err(l.no, l.indent as u32 + 1, "unexpected indentation"));
        }
        Ok(Yaml {
            value: YamlValue::Map(entries),
            line: start_line,
            col: start_col,
        })
    }
}

/// Parse a value written on one line: flow collection, quoted or plain scalar.
fn parse_inline(s: &str, no: u32, col0: usize, depth: usize) -> Result<Yaml, YamlError> {
    let chars: Vec<char> = s.chars().collect();
    let first = chars[0];
    let col = col0 as u32 + 1;
    if first == '[' || first == '{' {
        let mut f = Flow {
            chars: &chars,
            pos: 0,
            no,
            col0,
        };
        let v = f.parse_value(depth, false)?;
        f.skip_ws();
        if f.pos < chars.len() {
            return Err(f.fail("unexpected text after the flow collection"));
        }
        return Ok(v);
    }
    if first == '"' || first == '\'' {
        return match parse_quoted(&chars, 0) {
            Ok((text, end)) => {
                if end < chars.len() {
                    Err(err(
                        no,
                        (col0 + end) as u32 + 1,
                        "unexpected text after the quoted string",
                    ))
                } else {
                    Ok(Yaml {
                        value: YamlValue::Str(text),
                        line: no,
                        col,
                    })
                }
            }
            Err((at, msg)) => Err(err(no, (col0 + at) as u32 + 1, &msg)),
        };
    }
    if let Some(msg) = unsupported_indicator(first) {
        return Err(err(no, col, msg));
    }
    // A plain scalar. A colon followed by a space (or ending it) would start a mapping.
    if let Some(j) =
        (0..chars.len()).find(|&j| chars[j] == ':' && (j + 1 == chars.len() || chars[j + 1] == ' '))
    {
        return Err(err(
            no,
            (col0 + j) as u32 + 1,
            "a `:` inside text must be quoted",
        ));
    }
    Ok(Yaml {
        value: resolve_plain(s, no, col)?,
        line: no,
        col,
    })
}

struct Flow<'a> {
    chars: &'a [char],
    pos: usize,
    no: u32,
    col0: usize,
}

impl Flow<'_> {
    fn fail(&self, msg: &str) -> YamlError {
        err(self.no, (self.col0 + self.pos) as u32 + 1, msg)
    }

    fn skip_ws(&mut self) {
        while self.pos < self.chars.len() && self.chars[self.pos] == ' ' {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn parse_value(&mut self, depth: usize, _in_key: bool) -> Result<Yaml, YamlError> {
        self.skip_ws();
        let col = (self.col0 + self.pos) as u32 + 1;
        match self.peek() {
            None => Err(self.fail("a value is missing")),
            Some(',') | Some(']') | Some('}') => Err(self.fail("a value is missing")),
            Some('[') => self.parse_seq(depth),
            Some('{') => self.parse_map(depth),
            Some(q) if q == '"' || q == '\'' => match parse_quoted(self.chars, self.pos) {
                Ok((text, end)) => {
                    self.pos = end;
                    Ok(Yaml {
                        value: YamlValue::Str(text),
                        line: self.no,
                        col,
                    })
                }
                Err((at, msg)) => Err(err(self.no, (self.col0 + at) as u32 + 1, &msg)),
            },
            Some(c) => {
                if let Some(msg) = unsupported_indicator(c) {
                    return Err(self.fail(msg));
                }
                let start = self.pos;
                while let Some(c) = self.peek() {
                    if c == ',' || c == ']' || c == '}' {
                        break;
                    }
                    if c == ':'
                        && self
                            .chars
                            .get(self.pos + 1)
                            .is_none_or(|n| *n == ' ' || *n == ',' || *n == '}' || *n == ']')
                    {
                        return Err(self.fail("a `:` inside text must be quoted"));
                    }
                    self.pos += 1;
                }
                let text: String = self.chars[start..self.pos].iter().collect();
                let text = text.trim_end();
                if text.is_empty() {
                    return Err(self.fail("a value is missing"));
                }
                Ok(Yaml {
                    value: resolve_plain(text, self.no, col)?,
                    line: self.no,
                    col,
                })
            }
        }
    }

    fn parse_seq(&mut self, depth: usize) -> Result<Yaml, YamlError> {
        if depth + 1 > YAML_MAX_DEPTH {
            return Err(self.fail("nesting is deeper than 8 levels"));
        }
        let (line, col) = (self.no, (self.col0 + self.pos) as u32 + 1);
        self.pos += 1; // '['
        let mut items = Vec::new();
        loop {
            self.skip_ws();
            match self.peek() {
                None => return Err(err(line, col, "the `[` is never closed")),
                Some(']') => {
                    self.pos += 1;
                    break;
                }
                _ => {}
            }
            items.push(self.parse_value(depth + 1, false)?);
            self.skip_ws();
            match self.peek() {
                Some(',') => self.pos += 1,
                Some(']') => {
                    self.pos += 1;
                    break;
                }
                None => return Err(err(line, col, "the `[` is never closed")),
                _ => return Err(self.fail("expected `,` or `]`")),
            }
        }
        Ok(Yaml {
            value: YamlValue::Seq(items),
            line,
            col,
        })
    }

    fn parse_map(&mut self, depth: usize) -> Result<Yaml, YamlError> {
        if depth + 1 > YAML_MAX_DEPTH {
            return Err(self.fail("nesting is deeper than 8 levels"));
        }
        let (line, col) = (self.no, (self.col0 + self.pos) as u32 + 1);
        self.pos += 1; // '{'
        let mut entries: Vec<YamlEntry> = Vec::new();
        loop {
            self.skip_ws();
            match self.peek() {
                None => return Err(err(line, col, "the `{` is never closed")),
                Some('}') => {
                    self.pos += 1;
                    break;
                }
                _ => {}
            }
            let key_col = (self.col0 + self.pos) as u32 + 1;
            let key = match self.peek() {
                Some(q) if q == '"' || q == '\'' => match parse_quoted(self.chars, self.pos) {
                    Ok((t, end)) => {
                        self.pos = end;
                        t
                    }
                    Err((at, msg)) => return Err(err(self.no, (self.col0 + at) as u32 + 1, &msg)),
                },
                Some(c) => {
                    if let Some(msg) = unsupported_indicator(c) {
                        return Err(self.fail(msg));
                    }
                    let start = self.pos;
                    while let Some(c) = self.peek() {
                        if c == ',' || c == '}' || c == ']' || c == '{' || c == '[' {
                            break;
                        }
                        if c == ':'
                            && self
                                .chars
                                .get(self.pos + 1)
                                .is_none_or(|n| *n == ' ' || *n == ',' || *n == '}')
                        {
                            break;
                        }
                        self.pos += 1;
                    }
                    let t: String = self.chars[start..self.pos].iter().collect();
                    t.trim_end().to_string()
                }
                None => return Err(err(line, col, "the `{` is never closed")),
            };
            if key.is_empty() {
                return Err(self.fail("a key is missing"));
            }
            if key == "<<" {
                return Err(err(self.no, key_col, "merge keys are not supported"));
            }
            if entries.iter().any(|e| e.key == key) {
                return Err(err(self.no, key_col, &format!("duplicate key `{key}`")));
            }
            self.skip_ws();
            if self.peek() != Some(':') {
                return Err(self.fail("expected `:` after a key"));
            }
            self.pos += 1;
            self.skip_ws();
            let value = match self.peek() {
                Some(',') | Some('}') => Yaml {
                    value: YamlValue::Null,
                    line: self.no,
                    col: (self.col0 + self.pos) as u32 + 1,
                },
                _ => self.parse_value(depth + 1, false)?,
            };
            entries.push(YamlEntry {
                key,
                line: self.no,
                col: key_col,
                value,
            });
            self.skip_ws();
            match self.peek() {
                Some(',') => self.pos += 1,
                Some('}') => {
                    self.pos += 1;
                    break;
                }
                None => return Err(err(line, col, "the `{` is never closed")),
                _ => return Err(self.fail("expected `,` or `}`")),
            }
        }
        Ok(Yaml {
            value: YamlValue::Map(entries),
            line,
            col,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(s: &str) -> Yaml {
        parse_yaml(s).unwrap_or_else(|e| panic!("{s:?} failed: {e}"))
    }

    fn bad(s: &str) -> YamlError {
        match parse_yaml(s) {
            Ok(v) => panic!("{s:?} should fail, got {v:?}"),
            Err(e) => e,
        }
    }

    #[test]
    fn the_chart_example_of_the_specification_parses() {
        let y = ok(
            "type: bar                  # bar | line\ntitle: Notes per month\nx: { label: Month }\ny: { label: Notes, min: 0 }\nlabels: [Jan, Feb, Mar]\nseries:\n  - name: 2026\n    values: [12, 18, 15]\n",
        );
        assert_eq!(y.get("type").and_then(Yaml::as_str), Some("bar"));
        assert_eq!(
            y.get("y").and_then(|m| m.get("min")).and_then(Yaml::as_i64),
            Some(0)
        );
        let series = y.get("series").and_then(Yaml::as_seq).expect("series");
        assert_eq!(series.len(), 1);
        assert_eq!(series[0].get("name").and_then(Yaml::as_i64), Some(2026));
        let values = series[0]
            .get("values")
            .and_then(Yaml::as_seq)
            .expect("values");
        assert_eq!(
            values.iter().filter_map(Yaml::as_f64).collect::<Vec<_>>(),
            vec![12.0, 18.0, 15.0]
        );
    }

    #[test]
    fn the_query_example_of_the_specification_parses() {
        let y = ok(
            "from: tasks\nwhere:\n  status: open\n  due: { before: today+7d }\n  tags: { contains: work }\nsort: [due, -priority]\ngroup: due:week\nlimit: 100\nview: tasks\n",
        );
        assert_eq!(y.get("from").and_then(Yaml::as_str), Some("tasks"));
        assert_eq!(y.get("group").and_then(Yaml::as_str), Some("due:week"));
        assert_eq!(y.get("limit").and_then(Yaml::as_i64), Some(100));
        let sort = y.get("sort").and_then(Yaml::as_seq).expect("sort");
        assert_eq!(sort[1].as_str(), Some("-priority"));
        let due = y.get("where").and_then(|w| w.get("due")).expect("due");
        assert_eq!(due.get("before").and_then(Yaml::as_str), Some("today+7d"));
    }

    #[test]
    fn scalars_have_exactly_the_types_of_the_subset() {
        let y = ok(
            "a: 12\nb: -3\nc: 1.5\nd: 2e3\ne: true\nf: false\ng: null\nh: ~\ni: yes\nj: no\nk: 2026-10-29\nl:\nm: 'it''s'\nn: \"a\\tb\\u0041\"\n",
        );
        assert_eq!(y.get("a").and_then(Yaml::as_i64), Some(12));
        assert_eq!(y.get("b").and_then(Yaml::as_i64), Some(-3));
        assert_eq!(y.get("c").and_then(Yaml::as_f64), Some(1.5));
        assert_eq!(y.get("d").and_then(Yaml::as_f64), Some(2000.0));
        assert_eq!(y.get("e").and_then(Yaml::as_bool), Some(true));
        assert_eq!(y.get("f").and_then(Yaml::as_bool), Some(false));
        assert!(y.get("g").is_some_and(Yaml::is_null));
        assert!(y.get("h").is_some_and(Yaml::is_null));
        assert_eq!(y.get("i").and_then(Yaml::as_str), Some("yes"));
        assert_eq!(y.get("j").and_then(Yaml::as_str), Some("no"));
        assert_eq!(y.get("k").and_then(Yaml::as_str), Some("2026-10-29"));
        assert!(y.get("l").is_some_and(Yaml::is_null));
        assert_eq!(y.get("m").and_then(Yaml::as_str), Some("it's"));
        assert_eq!(y.get("n").and_then(Yaml::as_str), Some("a\tbA"));
    }

    #[test]
    fn comments_are_ignored_but_a_hash_inside_text_or_quotes_is_kept() {
        let y = ok("# top\na: x#y # tail\nb: \"has # inside\"\nc: 'a # b'\n\n# end\n");
        assert_eq!(y.get("a").and_then(Yaml::as_str), Some("x#y"));
        assert_eq!(y.get("b").and_then(Yaml::as_str), Some("has # inside"));
        assert_eq!(y.get("c").and_then(Yaml::as_str), Some("a # b"));
    }

    #[test]
    fn sequences_of_mappings_and_nested_sequences_work() {
        let y = ok(
            "series:\n  - name: A\n    values: [1, 2]\n  - name: B\n    values: [3, 4]\npoints:\n  - [1, 2]\n  - [3, 4]\nplain:\n  - one\n  - two\nsame:\n- x\n- y\n",
        );
        assert_eq!(
            y.get("series").and_then(Yaml::as_seq).map(<[Yaml]>::len),
            Some(2)
        );
        assert_eq!(
            y.get("plain").and_then(Yaml::as_seq).map(<[Yaml]>::len),
            Some(2)
        );
        assert_eq!(
            y.get("same").and_then(Yaml::as_seq).map(<[Yaml]>::len),
            Some(2)
        );
        let p = y.get("points").and_then(Yaml::as_seq).expect("points");
        assert_eq!(p[1].as_seq().map(<[Yaml]>::len), Some(2));
    }

    #[test]
    fn flow_collections_nest_and_report_columns() {
        let y = ok("a: { b: [1, { c: d }], e: '' }\n");
        let b = y
            .get("a")
            .and_then(|a| a.get("b"))
            .and_then(Yaml::as_seq)
            .expect("b");
        assert_eq!(b[1].get("c").and_then(Yaml::as_str), Some("d"));
        let e = bad("a: [1, 2\n");
        assert_eq!((e.line, e.col), (1, 4));
        let e = bad("a: [1 2 }\n");
        assert_eq!(e.line, 1);
    }

    #[test]
    fn positions_of_values_and_keys_are_one_based_characters() {
        let y = ok("é: 1\nkey:   value\n");
        let map = y.as_map().expect("map");
        assert_eq!((map[0].line, map[0].col), (1, 1));
        assert_eq!((map[1].value.line, map[1].value.col), (2, 8));
    }

    #[test]
    fn an_empty_or_comment_only_source_is_null() {
        assert!(ok("").is_null());
        assert!(ok("  \n# nothing\n").is_null());
    }

    #[test]
    fn anchors_aliases_tags_merge_keys_and_block_scalars_are_errors_with_positions() {
        assert_eq!(bad("a: &x 1\n").message, "anchors are not supported");
        assert_eq!(bad("a: &x 1\n").col, 4);
        assert_eq!(bad("a: *x\n").message, "aliases are not supported");
        assert_eq!(bad("a: !!str 1\n").message, "tags are not supported");
        assert_eq!(bad("<<: {a: 1}\n").message, "merge keys are not supported");
        assert_eq!(bad("a:\n  <<: x\n").line, 2);
        assert!(bad("a: |\n  text\n").message.starts_with("block scalars"));
        assert!(bad("a: [&x 1]\n").message.starts_with("anchors"));
        assert!(bad("&x a: 1\n").message.starts_with("anchors"));
    }

    #[test]
    fn multiple_documents_and_tab_indentation_are_errors() {
        assert!(bad("a: 1\n---\nb: 2\n").message.contains("document"));
        assert_eq!(bad("a: 1\n---\nb: 2\n").line, 2);
        assert!(bad("---\na: 1\n").message.contains("document"));
        let e = bad("a:\n\tb: 1\n");
        assert_eq!((e.line, e.col), (2, 1));
        assert!(e.message.contains("tabs"));
    }

    #[test]
    fn duplicate_keys_are_errors_at_the_second_key() {
        let e = bad("a: 1\nb: 2\na: 3\n");
        assert_eq!((e.line, e.col), (3, 1));
        assert_eq!(e.message, "duplicate key `a`");
        assert!(bad("a: { b: 1, b: 2 }\n").message.contains("duplicate"));
    }

    #[test]
    fn depth_over_eight_and_size_over_sixteen_kb_are_errors() {
        let mut deep = String::new();
        for i in 0..9 {
            deep.push_str(&" ".repeat(i * 2));
            deep.push_str(&format!("k{i}:\n"));
        }
        deep.push_str(&" ".repeat(18));
        deep.push_str("v: 1\n");
        assert!(bad(&deep).message.contains("deeper than 8"));
        let mut ok_deep = String::new();
        for i in 0..7 {
            ok_deep.push_str(&" ".repeat(i * 2));
            ok_deep.push_str(&format!("k{i}:\n"));
        }
        ok_deep.push_str(&" ".repeat(14));
        ok_deep.push_str("v: 1\n");
        assert!(parse_yaml(&ok_deep).is_ok());
        assert!(
            bad(&"[".repeat(20)).message.contains("deeper")
                || bad(&"[".repeat(20)).message.contains("never closed")
        );
        let big = format!("a: {}\n", "x".repeat(YAML_MAX_BYTES));
        assert_eq!(bad(&big).message, "the block is larger than 16 KB");
    }

    #[test]
    fn numbers_out_of_range_and_control_characters_are_errors() {
        assert!(
            bad("a: 99999999999999999999\n")
                .message
                .contains("too large")
        );
        assert!(bad("a: 1e999\n").message.contains("out of range"));
        assert!(bad("a: x\u{0}y\n").message.contains("control"));
        assert_eq!(
            ok("a: .inf\n").get("a").and_then(Yaml::as_str),
            Some(".inf")
        );
    }

    #[test]
    fn a_colon_inside_plain_text_must_be_quoted() {
        assert!(bad("title: Notes: per month\n").message.contains("quoted"));
        assert_eq!(
            ok("title: 'Notes: per month'\n")
                .get("title")
                .and_then(Yaml::as_str),
            Some("Notes: per month")
        );
        assert_eq!(
            ok("t: 12:30\n").get("t").and_then(Yaml::as_str),
            Some("12:30")
        );
    }

    #[test]
    fn bad_indentation_and_stray_lines_are_errors() {
        assert!(bad("a: 1\n  b: 2\n").message.contains("indentation"));
        assert!(bad("a:\n  b: 1\n c: 2\n").line >= 3);
        assert!(bad("a: 1\njust text\n").message.contains("key: value"));
    }

    #[test]
    fn crlf_line_ends_are_accepted() {
        let y = ok("a: 1\r\nb:\r\n  - x\r\n");
        assert_eq!(y.get("a").and_then(Yaml::as_i64), Some(1));
        assert_eq!(
            y.get("b").and_then(Yaml::as_seq).map(<[Yaml]>::len),
            Some(1)
        );
    }

    #[test]
    fn hostile_input_never_panics() {
        let pieces = [
            "a", ": ", "- ", "[", "]", "{", "}", ",", "\"", "'", "#", "&", "*", "!", "|", ">",
            "\t", "\n", "  ", "---", "<<", "\\", "é", "9", ".", "e", "-", "~", " ",
        ];
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        for _ in 0..3000 {
            let mut s = String::new();
            let n = (state % 40) as usize + 1;
            for _ in 0..n {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                s.push_str(pieces[(state % pieces.len() as u64) as usize]);
            }
            let _ = parse_yaml(&s);
        }
    }
}
