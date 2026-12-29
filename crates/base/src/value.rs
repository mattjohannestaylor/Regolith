//! Runtime values, coercions, dates, durations and regular expressions for Bases.
//!
//! Values are pure data with no references to the vault or the UI. Numbers are IEEE-754 `f64` and
//! follow JavaScript's `ToString`/truthiness/coercion rules where the Bases docs say the expression
//! language follows JavaScript; strings use UTF-16 code units for `.length`, `.slice()` and
//! indexing to match JavaScript on emoji and combining marks. Dates are instants with millisecond
//! precision plus the local UTC offset used for their civil fields; calendar month/year
//! arithmetic is done in those civil fields and fixed units are exact milliseconds.

use crate::yaml::Span;
use jiff::tz::TimeZone;

/// A date or date-time instant with millisecond precision and its local UTC offset.
#[derive(Clone, Copy, Debug)]
pub struct DateValue {
    /// Milliseconds since 1970-01-01T00:00:00Z.
    pub epoch_ms: i64,
    /// Local UTC offset in seconds east of UTC used to display and edit civil fields.
    pub offset_secs: i32,
    /// Parsed from a date-only literal or `date()` strip; displayed without a time.
    pub date_only: bool,
    /// The literal carried an explicit `Z`/`±HH:MM` offset; preserve it on time/calendar edits.
    pub explicit_offset: bool,
}

impl PartialEq for DateValue {
    fn eq(&self, other: &Self) -> bool {
        self.epoch_ms == other.epoch_ms
    }
}

/// A duration: calendar months plus fixed milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct DurationValue {
    /// Whole calendar months (years are 12).
    pub months: i64,
    /// Fixed milliseconds.
    pub millis: i64,
}

/// A link value. `resolved` is the vault path when the link resolves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkValue {
    /// Target text as written.
    pub target: String,
    /// Resolved vault path, if any.
    pub resolved: Option<String>,
    /// Optional display text.
    pub display: Option<String>,
}

/// A regex literal value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegexValue {
    /// Pattern without slashes.
    pub pattern: String,
    /// Flags, in source order.
    pub flags: String,
}

/// A value produced by an expression or read from a property.
#[derive(Clone, Debug)]
pub enum Value {
    /// No value / missing property.
    Null,
    /// Boolean.
    Bool(bool),
    /// Number (`f64`).
    Number(f64),
    /// String.
    String(String),
    /// Date or date-time.
    Date(DateValue),
    /// Duration.
    Duration(DurationValue),
    /// List.
    List(Vec<Value>),
    /// Object, preserving insertion order.
    Object(Vec<(String, Value)>),
    /// Vault file reference (path relative to the vault root).
    File(String),
    /// Wiki/markdown link.
    Link(LinkValue),
    /// URL value.
    Url(String),
    /// Render helper: image path/URL.
    Image(String),
    /// Render helper: icon name.
    Icon(String),
    /// Render helper: HTML string (sanitized by the UI layer before display).
    Html(String),
    /// Regex literal.
    Regex(RegexValue),
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Value::Null, Value::Null) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Number(a), Value::Number(b)) => a == b,
            (Value::String(a), Value::String(b)) => a == b,
            (Value::Date(a), Value::Date(b)) => a == b,
            (Value::Duration(a), Value::Duration(b)) => a == b,
            (Value::List(a), Value::List(b)) => a == b,
            (Value::Object(a), Value::Object(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .all(|(k, v)| b.iter().any(|(k2, v2)| k == k2 && v == v2))
            }
            (Value::File(a), Value::File(b)) => a == b,
            (Value::Link(a), Value::Link(b)) => a == b,
            (Value::Url(a), Value::Url(b)) => a == b,
            (Value::Image(a), Value::Image(b)) => a == b,
            (Value::Icon(a), Value::Icon(b)) => a == b,
            (Value::Html(a), Value::Html(b)) => a == b,
            (Value::Regex(a), Value::Regex(b)) => a == b,
            _ => false,
        }
    }
}

impl Value {
    /// A short type name for `isType()` and diagnostics.
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(_) => "number",
            Value::String(_) => "string",
            Value::Date(_) => "date",
            Value::Duration(_) => "duration",
            Value::List(_) => "list",
            Value::Object(_) => "object",
            Value::File(_) => "file",
            Value::Link(_) => "link",
            Value::Url(_) => "url",
            Value::Image(_) => "image",
            Value::Icon(_) => "icon",
            Value::Html(_) => "html",
            Value::Regex(_) => "regex",
        }
    }

    /// Object field lookup.
    pub fn object_get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Whether this is `null`.
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }
}

/// JavaScript-like truthiness (empty lists and objects are true, matching JS).
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => *n != 0.0 && !n.is_nan(),
        Value::String(s) => !s.is_empty(),
        Value::Url(s) => !s.is_empty(),
        Value::Html(s) => !s.is_empty(),
        _ => true,
    }
}

/// Whether the value is "empty" for `isEmpty()` and the Empty/Filled summaries. Null is empty,
/// as is the empty string/list/object; numbers, booleans, dates and durations are never empty.
pub fn is_empty(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(s) | Value::Url(s) | Value::Html(s) => s.is_empty(),
        Value::List(items) => items.is_empty(),
        Value::Object(fields) => fields.is_empty(),
        _ => false,
    }
}

/// `isType(type)` with the documented type names and common aliases.
pub fn is_type(value: &Value, wanted: &str) -> bool {
    let wanted = wanted.trim().to_ascii_lowercase();
    let alias = match wanted.as_str() {
        "bool" => "boolean",
        "str" | "text" => "string",
        "num" => "number",
        "array" => "list",
        "map" | "record" => "object",
        "datetime" | "date-time" => "date",
        "regexp" => "regex",
        other => other,
    };
    value.type_name() == alias || (alias == "date" && matches!(value, Value::Date(_)))
}

/// `ToString` for diagnostics and string concatenation (JavaScript-like).
pub fn to_js_string(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => js_number_to_string(*n),
        Value::String(s) => s.clone(),
        Value::Date(d) => d.display(),
        Value::Duration(d) => d.display(),
        Value::List(items) => items.iter().map(to_js_string).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".to_string(),
        Value::File(path) => path.clone(),
        Value::Link(link) => link.display.clone().unwrap_or_else(|| link.target.clone()),
        Value::Url(u) => u.clone(),
        Value::Image(s) => s.clone(),
        Value::Icon(s) => s.clone(),
        Value::Html(s) => s.clone(),
        Value::Regex(r) => format!("/{}/{}", r.pattern, r.flags),
    }
}

/// Display text for a cell in a view or CSV. Unlike `to_js_string`, null is empty and lists are
/// joined with `, `, matching Obsidian's cell rendering.
pub fn display_text(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => js_number_to_string(*n),
        Value::String(s) => s.clone(),
        Value::Date(d) => d.display(),
        Value::Duration(d) => d.display(),
        Value::List(items) => items
            .iter()
            .map(display_text)
            .collect::<Vec<_>>()
            .join(", "),
        Value::Object(fields) => fields
            .iter()
            .map(|(k, v)| format!("{k}: {}", display_text(v)))
            .collect::<Vec<_>>()
            .join(", "),
        Value::File(path) => path.clone(),
        Value::Link(link) => link.display.clone().unwrap_or_else(|| link.target.clone()),
        Value::Url(u) => u.clone(),
        Value::Image(s) => s.clone(),
        Value::Icon(s) => s.clone(),
        Value::Html(s) => s.clone(),
        Value::Regex(r) => format!("/{}/{}", r.pattern, r.flags),
    }
}

/// JavaScript-like number formatting: `-0` is `0`, NaN/Infinity spelled as in JavaScript, trailing
/// `.0` omitted, scientific notation for very large/small magnitudes.
pub fn js_number_to_string(n: f64) -> String {
    if n.is_nan() {
        return "NaN".to_string();
    }
    if n == f64::INFINITY {
        return "Infinity".to_string();
    }
    if n == f64::NEG_INFINITY {
        return "-Infinity".to_string();
    }
    if n == 0.0 {
        return "0".to_string();
    }
    let abs = n.abs();
    if abs >= 1e21 || abs < 1e-6 {
        let s = format!("{n:e}");
        if let Some((mant, exp)) = s.split_once('e') {
            let exp_val: i32 = exp.parse().unwrap_or(0);
            let sign = if exp_val >= 0 { "+" } else { "" };
            return format!("{mant}e{sign}{exp_val}");
        }
        return s;
    }
    format!("{n}")
}

/// Coerce a value to a number for arithmetic, following JavaScript-like rules.
pub fn to_number(value: &Value) -> Result<f64, String> {
    match value {
        Value::Null => Ok(0.0),
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Value::Number(n) => Ok(*n),
        Value::String(s) | Value::Url(s) => parse_number_string(s),
        Value::Date(d) => Ok(d.epoch_ms as f64),
        Value::Duration(_) => Err(
            "a duration is not a number; read `.days`, `.hours`, `.minutes` or `.seconds` first"
                .to_string(),
        ),
        other => Ok(parse_number_string(&to_js_string(other)).unwrap_or(f64::NAN)),
    }
}

/// Parse a numeric string the way JavaScript's `Number()` does for the common cases.
pub fn parse_number_string(s: &str) -> Result<f64, String> {
    let t = s.trim();
    if t.is_empty() {
        return Ok(0.0);
    }
    match t {
        "Infinity" | "+Infinity" => return Ok(f64::INFINITY),
        "-Infinity" => return Ok(f64::NEG_INFINITY),
        "NaN" => return Ok(f64::NAN),
        _ => {}
    }
    let (radix, digits) = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        (16, h)
    } else if let Some(o) = t.strip_prefix("0o").or_else(|| t.strip_prefix("0O")) {
        (8, o)
    } else if let Some(b) = t.strip_prefix("0b").or_else(|| t.strip_prefix("0B")) {
        (2, b)
    } else {
        (10, t)
    };
    if radix != 10 {
        return i128::from_str_radix(digits, radix)
            .map(|v| v as f64)
            .map_err(|_| format!("`{s}` is not a number"));
    }
    // Reject Rust-specific spellings that JavaScript does not accept.
    if t.starts_with([' ', '\t']) || t == "." || t == "+" || t == "-" || t == "_" {
        return Err(format!("`{s}` is not a number"));
    }
    // `f64::from_str` accepts `inf`/`nan`; those spellings are not JavaScript numbers.
    if t.chars()
        .any(|c| c.is_ascii_alphabetic() && !matches!(c, 'e' | 'E'))
    {
        return Err(format!("`{s}` is not a number"));
    }
    t.parse::<f64>()
        .map_err(|_| format!("`{s}` is not a number"))
}

/// Strict equality (`===`): same type (numbers by value, NaN unequal, dates by instant).
pub fn strict_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Number(x), Value::Number(y)) => x == y,
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Url(x), Value::Url(y)) => x == y,
        (Value::Date(x), Value::Date(y)) => x.epoch_ms == y.epoch_ms,
        (Value::Duration(x), Value::Duration(y)) => x == y,
        (Value::List(x), Value::List(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| strict_eq(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.iter().any(|(k2, v2)| k == k2 && strict_eq(v, v2)))
        }
        (Value::File(x), Value::File(y)) => paths_eq(x, y),
        (Value::Link(x), Value::Link(y)) => links_eq(x, y),
        (Value::Image(x), Value::Image(y)) => x == y,
        (Value::Icon(x), Value::Icon(y)) => x == y,
        (Value::Html(x), Value::Html(y)) => x == y,
        (Value::Regex(x), Value::Regex(y)) => x == y,
        _ => false,
    }
}

/// Loose equality (`==`): JavaScript-like primitive coercion plus Bases' link/file rules.
pub fn loose_eq(a: &Value, b: &Value) -> bool {
    // Links and files compare by resolved vault path, or unresolved identical link text.
    match (a, b) {
        (Value::Link(l), Value::File(f)) | (Value::File(f), Value::Link(l)) => {
            return link_matches_file(l, f);
        }
        (Value::Link(x), Value::Link(y)) => return links_eq(x, y),
        _ => {}
    }
    if strict_eq(a, b) {
        return true;
    }
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Null, _) | (_, Value::Null) => false,
        (Value::String(x), Value::String(y)) => x == y,
        (Value::Bool(_), _)
        | (_, Value::Bool(_))
        | (Value::Number(_), _)
        | (_, Value::Number(_)) => match (to_number(a), to_number(b)) {
            (Ok(x), Ok(y)) => x == y,
            _ => false,
        },
        (Value::Url(x), Value::String(y)) | (Value::String(y), Value::Url(x)) => x == y,
        _ => false,
    }
}

fn paths_eq(a: &str, b: &str) -> bool {
    a == b || regolith_markdown_index::fold_text(a) == regolith_markdown_index::fold_text(b)
}

fn link_matches_file(link: &LinkValue, file: &str) -> bool {
    if let Some(resolved) = &link.resolved {
        return paths_eq(resolved, file);
    }
    // An unresolved link matches a file by target text, path without extension, basename or stem.
    let raw_target = link.target.split('#').next().unwrap_or("");
    let target = raw_target.trim().trim_start_matches('/');
    if target.is_empty() {
        return false;
    }
    let file_name = file.rsplit('/').next().unwrap_or(file);
    let stem = file_name.rsplit_once('.').map_or(file_name, |(s, _)| s);
    let file_no_ext = match file.rfind('/') {
        Some(i) => format!("{}/{}", &file[..i], stem),
        None => stem.to_string(),
    };
    target == file
        || target == file_name
        || target == stem
        || target == file_no_ext
        || paths_eq(target, file)
        || paths_eq(target, file_name)
        || paths_eq(target, &file_no_ext)
}

fn links_eq(a: &LinkValue, b: &LinkValue) -> bool {
    match (&a.resolved, &b.resolved) {
        (Some(x), Some(y)) => paths_eq(x, y),
        (None, None) => a.target == b.target,
        (Some(x), None) => paths_eq(x, &b.target),
        (None, Some(y)) => paths_eq(&a.target, y),
    }
}

/// Compare two values for ordering (`< <= > >=`, sorting, grouping). Returns `None` when the
/// values are not comparable (NaN, mismatched non-numeric types). Nulls are handled by callers.
pub fn compare_values(a: &Value, b: &Value) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering;
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.partial_cmp(y),
        (Value::String(x), Value::String(y)) => Some(cmp_text(x, y)),
        (Value::Url(x), Value::Url(y)) => Some(cmp_text(x, y)),
        (Value::Date(x), Value::Date(y)) => Some(x.epoch_ms.cmp(&y.epoch_ms)),
        (Value::Duration(x), Value::Duration(y)) => {
            let xa = x.months as i128 * 30 * 86_400_000 + x.millis as i128;
            let ya = y.months as i128 * 30 * 86_400_000 + y.millis as i128;
            Some(xa.cmp(&ya))
        }
        (Value::Bool(x), Value::Bool(y)) => Some(x.cmp(y)),
        (Value::File(x), Value::File(y)) => Some(cmp_text(x, y)),
        (Value::Link(x), Value::Link(y)) => Some(cmp_text(
            &to_js_string(&Value::Link(x.clone())),
            &to_js_string(&Value::Link(y.clone())),
        )),
        // Numeric strings coerce when compared with numbers (JavaScript relational rules).
        (Value::Number(_), Value::String(_))
        | (Value::String(_), Value::Number(_))
        | (Value::Bool(_), Value::Number(_))
        | (Value::Number(_), Value::Bool(_))
        | (Value::Bool(_), Value::String(_))
        | (Value::String(_), Value::Bool(_)) => {
            let x = to_number(a).ok()?;
            let y = to_number(b).ok()?;
            x.partial_cmp(&y)
        }
        (Value::Null, Value::Null) => Some(Ordering::Equal),
        _ => None,
    }
}

/// Case-folded text ordering with a deterministic original-string tie-break.
pub fn cmp_text(a: &str, b: &str) -> std::cmp::Ordering {
    regolith_markdown_index::fold_text(a)
        .cmp(&regolith_markdown_index::fold_text(b))
        .then_with(|| a.cmp(b))
}

/// JS UTF-16 code-unit length (emoji count as two).
pub fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// JS `String.prototype.slice(start, end)` in UTF-16 code units. Negative indices count from the
/// end; out-of-range indices clamp. A cut inside a surrogate pair becomes U+FFFD.
pub fn utf16_slice(s: &str, start: i64, end: Option<i64>) -> String {
    let units: Vec<u16> = s.encode_utf16().collect();
    let len = units.len() as i64;
    let norm = |i: i64| -> usize {
        if i < 0 {
            (len + i).clamp(0, len) as usize
        } else {
            i.clamp(0, len) as usize
        }
    };
    let from = norm(start);
    let to = match end {
        Some(e) => norm(e),
        None => len as usize,
    };
    if to <= from {
        return String::new();
    }
    String::from_utf16_lossy(&units[from..to])
}

/// JS `String.prototype.length` helper for a substring code unit at `index`, as a one-unit string.
pub fn utf16_unit_at(s: &str, index: i64) -> Value {
    let units: Vec<u16> = s.encode_utf16().collect();
    if index < 0 || index as usize >= units.len() {
        return Value::Null;
    }
    Value::String(String::from_utf16_lossy(&[units[index as usize]]))
}

/// Escape text for safe insertion into HTML (`escapeHTML`).
pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

// ---- dates -------------------------------------------------------------------------------------

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
            if leap { 29 } else { 28 }
        }
        _ => 30,
    }
}

impl DateValue {
    /// Build from local civil fields and a UTC offset (seconds east of UTC). Validates the date.
    #[allow(clippy::too_many_arguments)]
    pub fn from_local(
        year: i64,
        month: i64,
        day: i64,
        hour: i64,
        minute: i64,
        second: i64,
        millis: i64,
        offset_secs: i32,
        date_only: bool,
    ) -> Result<DateValue, String> {
        if !(1..=12).contains(&month) {
            return Err(format!("month {month} is out of range (1-12)"));
        }
        let max_day = days_in_month(year, month);
        if !(1..=max_day).contains(&day) {
            return Err(format!(
                "day {day} is out of range for {year:04}-{month:02}"
            ));
        }
        if !(0..=23).contains(&hour) || !(0..=59).contains(&minute) || !(0..=59).contains(&second) {
            return Err(format!(
                "time {hour:02}:{minute:02}:{second:02} is out of range"
            ));
        }
        if !(0..=999).contains(&millis) {
            return Err("milliseconds out of range".to_string());
        }
        let days = days_from_civil(year, month, day);
        let local_ms = days
            .checked_mul(86_400_000)
            .and_then(|d| {
                d.checked_add(hour * 3_600_000 + minute * 60_000 + second * 1_000 + millis)
            })
            .ok_or_else(|| "date is out of range".to_string())?;
        let epoch_ms = local_ms
            .checked_sub(i64::from(offset_secs) * 1000)
            .ok_or_else(|| "date is out of range".to_string())?;
        Ok(DateValue {
            epoch_ms,
            offset_secs,
            date_only,
            explicit_offset: false,
        })
    }

    /// Local civil fields `(year, month, day, hour, minute, second, millisecond)`.
    pub fn civil(&self) -> (i64, i64, i64, i64, i64, i64, i64) {
        let local_ms = self.epoch_ms + i64::from(self.offset_secs) * 1000;
        let days = local_ms.div_euclid(86_400_000);
        let rem = local_ms.rem_euclid(86_400_000);
        let (y, mo, d) = civil_from_days(days);
        let ms = rem % 1000;
        let secs = rem / 1000;
        let h = secs / 3600;
        let mi = (secs % 3600) / 60;
        let s = secs % 60;
        (y, mo, d, h, mi, s, ms)
    }

    /// Local calendar date.
    pub fn year(&self) -> i64 {
        self.civil().0
    }
    /// Month, 1-12.
    pub fn month(&self) -> i64 {
        self.civil().1
    }
    /// Day of month, 1-31.
    pub fn day(&self) -> i64 {
        self.civil().2
    }
    /// Hour, 0-23.
    pub fn hour(&self) -> i64 {
        self.civil().3
    }
    /// Minute, 0-59.
    pub fn minute(&self) -> i64 {
        self.civil().4
    }
    /// Second, 0-59.
    pub fn second(&self) -> i64 {
        self.civil().5
    }
    /// Millisecond, 0-999.
    pub fn millisecond(&self) -> i64 {
        self.civil().6
    }

    /// Strip the time of day (local midnight) keeping date-only display.
    pub fn strip_time(&self) -> DateValue {
        self.strip_time_zoned(None)
    }

    /// Strip to local midnight in `zone` when supplied, otherwise using the stored offset.
    pub fn strip_time_zoned(&self, zone: Option<&TimeZone>) -> DateValue {
        let (y, mo, d, _, _, _, _) = self.civil();
        let zone = if self.explicit_offset { None } else { zone };
        let mut stripped =
            local_date_in_zone(y, mo, d, 0, 0, 0, 0, self.offset_secs, true, zone).unwrap_or(*self);
        stripped.explicit_offset = self.explicit_offset;
        stripped
    }

    /// Add (`sign = 1`) or subtract (`sign = -1`) a duration: calendar months first in the local
    /// civil calendar (clamping the day, so Jan 31 + 1 month is Feb 28/29), then fixed milliseconds.
    pub fn add_duration(&self, duration: DurationValue, sign: i64) -> DateValue {
        self.add_duration_zoned(duration, sign, None)
    }

    /// Like [`DateValue::add_duration`], recalculating the local offset through `zone` so DST
    /// transitions keep the civil fields and later arithmetic correct.
    pub fn add_duration_zoned(
        &self,
        duration: DurationValue,
        sign: i64,
        zone: Option<&TimeZone>,
    ) -> DateValue {
        let zone = if self.explicit_offset { None } else { zone };
        let (y, mo, d, h, mi, s, ms) = self.civil();
        let months = duration.months.saturating_mul(sign);
        let total_months = y * 12 + (mo - 1) + months;
        let new_y = total_months.div_euclid(12);
        let new_mo = total_months.rem_euclid(12) + 1;
        let new_d = d.min(days_in_month(new_y, new_mo));
        let base = local_date_in_zone(
            new_y,
            new_mo,
            new_d,
            h,
            mi,
            s,
            ms,
            self.offset_secs,
            self.date_only,
            zone,
        )
        .unwrap_or(*self);
        let fixed = duration.millis.saturating_mul(sign);
        let epoch_ms = base.epoch_ms.saturating_add(fixed);
        let offset_secs = zone.map_or(base.offset_secs, |z| offset_secs_at(z, epoch_ms));
        DateValue {
            epoch_ms,
            offset_secs,
            date_only: base.date_only,
            explicit_offset: self.explicit_offset,
        }
    }

    /// Default cell display: date-only shows `YYYY-MM-DD`; date-times show `YYYY-MM-DD HH:mm`
    /// with seconds (and milliseconds) when nonzero.
    pub fn display(&self) -> String {
        let (y, mo, d, h, mi, s, ms) = self.civil();
        if self.date_only {
            return format!("{y:04}-{mo:02}-{d:02}");
        }
        if ms != 0 {
            format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}.{ms:03}")
        } else if s != 0 {
            format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}")
        } else {
            format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}")
        }
    }

    /// `time()`: the local time of day (`HH:mm`, with seconds when nonzero).
    pub fn time_string(&self) -> String {
        let (_, _, _, h, mi, s, ms) = self.civil();
        if ms != 0 {
            format!("{h:02}:{mi:02}:{s:02}.{ms:03}")
        } else if s != 0 {
            format!("{h:02}:{mi:02}:{s:02}")
        } else {
            format!("{h:02}:{mi:02}")
        }
    }

    /// A human relative phrase such as `in 2 days`, `3 hours ago` or `just now`.
    pub fn relative(&self, now_ms: i64) -> String {
        let diff = self.epoch_ms - now_ms;
        let abs = diff.abs();
        let suffix_ago = diff < 0;
        let phrase = |n: i64, unit: &str| {
            if n == 0 {
                "just now".to_string()
            } else if suffix_ago {
                format!("{n} {unit} ago")
            } else {
                format!("in {n} {unit}")
            }
        };
        let plural = |n: i64| if n == 1 { "" } else { "s" };
        let minute = 60_000i64;
        let hour = 60 * minute;
        let day = 24 * hour;
        if abs < 45_000 {
            "just now".to_string()
        } else if abs < 45 * minute {
            let n = ((abs as f64) / minute as f64).round() as i64;
            phrase(n, &format!("minute{}", plural(n)))
        } else if abs < 22 * hour {
            let n = ((abs as f64) / hour as f64).round() as i64;
            phrase(n, &format!("hour{}", plural(n)))
        } else if abs < 26 * day {
            let n = ((abs as f64) / day as f64).round() as i64;
            phrase(n, &format!("day{}", plural(n)))
        } else if abs < 320 * day {
            let n = ((abs as f64) / (30 * day) as f64).round() as i64;
            phrase(n, &format!("month{}", plural(n)))
        } else {
            let n = ((abs as f64) / (365 * day) as f64).round() as i64;
            phrase(n, &format!("year{}", plural(n)))
        }
    }

    /// Format with a Moment.js-style pattern subset.
    pub fn format_moment(&self, pattern: &str) -> String {
        let (y, mo, d, h, mi, s, ms) = self.civil();
        let months_long = [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ];
        let months_short = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        let weekdays_long = [
            "Sunday",
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
        ];
        let weekdays_short = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
        let weekday = (days_from_civil(y, mo, d) + 4).rem_euclid(7) as usize;
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        let offset_min = self.offset_secs / 60;
        let off_sign = if offset_min >= 0 { '+' } else { '-' };
        let off_abs = offset_min.abs();
        let tokens: &[(&str, String)] = &[
            ("YYYY", format!("{y:04}")),
            ("YY", format!("{:02}", y.rem_euclid(100))),
            ("MMMM", months_long[(mo - 1) as usize].to_string()),
            ("MMM", months_short[(mo - 1) as usize].to_string()),
            ("MM", format!("{mo:02}")),
            ("M", format!("{mo}")),
            ("DD", format!("{d:02}")),
            ("D", format!("{d}")),
            ("dddd", weekdays_long[weekday].to_string()),
            ("ddd", weekdays_short[weekday].to_string()),
            ("dd", weekdays_short[weekday][..2].to_string()),
            ("HH", format!("{h:02}")),
            ("H", format!("{h}")),
            ("hh", format!("{h12:02}")),
            ("h", format!("{h12}")),
            ("mm", format!("{mi:02}")),
            ("m", format!("{mi}")),
            ("ss", format!("{s:02}")),
            ("s", format!("{s}")),
            ("SSS", format!("{ms:03}")),
            ("A", if h < 12 { "AM" } else { "PM" }.to_string()),
            ("a", if h < 12 { "am" } else { "pm" }.to_string()),
            (
                "ZZ",
                format!("{off_sign}{:02}{:02}", off_abs / 60, off_abs % 60),
            ),
            (
                "Z",
                format!("{off_sign}{:02}:{:02}", off_abs / 60, off_abs % 60),
            ),
            ("X", format!("{}", self.epoch_ms.div_euclid(1000))),
            ("x", format!("{}", self.epoch_ms)),
        ];
        let mut out = String::new();
        let chars: Vec<char> = pattern.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            if chars[i] == '[' {
                // Literal text in brackets, as Moment.js.
                i += 1;
                while i < chars.len() && chars[i] != ']' {
                    out.push(chars[i]);
                    i += 1;
                }
                if i < chars.len() {
                    i += 1;
                }
                continue;
            }
            if chars[i] == '\\' && i + 1 < chars.len() {
                out.push(chars[i + 1]);
                i += 2;
                continue;
            }
            let rest: String = chars[i..].iter().collect();
            let mut matched = false;
            for (tok, value) in tokens {
                if rest.starts_with(tok) {
                    out.push_str(value);
                    i += tok.chars().count();
                    matched = true;
                    break;
                }
            }
            if !matched {
                out.push(chars[i]);
                i += 1;
            }
        }
        out
    }
}

/// The UTC offset (seconds east) of `zone` at the instant `epoch_ms`.
pub fn offset_secs_at(zone: &TimeZone, epoch_ms: i64) -> i32 {
    jiff::Timestamp::from_millisecond(epoch_ms)
        .ok()
        .map(|ts| ts.to_zoned(zone.clone()).offset().seconds())
        .unwrap_or(0)
}

/// Build a date from local civil fields, resolving DST through `zone` when one is injected.
/// Falls back to the fixed `offset_secs` conversion when `zone` is absent or out of range.
#[allow(clippy::too_many_arguments)]
fn local_date_in_zone(
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
    millis: i64,
    offset_secs: i32,
    date_only: bool,
    zone: Option<&TimeZone>,
) -> Result<DateValue, String> {
    if let Some(zone) = zone
        && let (Ok(y), Ok(mo), Ok(d), Ok(h), Ok(mi), Ok(s), Ok(ms)) = (
            i16::try_from(year),
            i8::try_from(month),
            i8::try_from(day),
            i8::try_from(hour),
            i8::try_from(minute),
            i8::try_from(second),
            i16::try_from(millis),
        )
        && let Ok(dt) = jiff::civil::DateTime::new(y, mo, d, h, mi, s, i32::from(ms) * 1_000_000)
        && let Ok(zoned) = dt.to_zoned(zone.clone())
    {
        return Ok(DateValue {
            epoch_ms: zoned.timestamp().as_millisecond(),
            offset_secs: zoned.offset().seconds(),
            date_only,
            explicit_offset: false,
        });
    }
    DateValue::from_local(
        year,
        month,
        day,
        hour,
        minute,
        second,
        millis,
        offset_secs,
        date_only,
    )
}

/// Parse an ISO-8601 date or date-time in `zone` (when injected), resolving local civil times
/// across DST boundaries. Explicit `Z`/offset suffixes keep their written offset.
pub fn parse_date_zoned(
    input: &str,
    offset_secs: i32,
    zone: Option<&TimeZone>,
) -> Result<DateValue, String> {
    parse_date_inner(input, offset_secs, zone)
}

/// Parse an ISO-8601 date or date-time, applying `offset_secs` when no explicit zone is present.
pub fn parse_date(input: &str, offset_secs: i32) -> Result<DateValue, String> {
    parse_date_inner(input, offset_secs, None)
}

fn parse_date_inner(
    input: &str,
    offset_secs: i32,
    zone: Option<&TimeZone>,
) -> Result<DateValue, String> {
    let s = input.trim();
    if s.len() < 10 {
        return Err(format!("`{input}` is not an ISO date"));
    }
    let bytes = s.as_bytes();
    let parse_part = |range: std::ops::Range<usize>| -> Result<i64, String> {
        s.get(range)
            .filter(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|p| p.parse::<i64>().ok())
            .ok_or_else(|| format!("`{input}` is not an ISO date"))
    };
    if bytes[4] != b'-' || bytes[7] != b'-' {
        return Err(format!("`{input}` is not an ISO date"));
    }
    let year = parse_part(0..4)?;
    let month = parse_part(5..7)?;
    let day = parse_part(8..10)?;
    if s.len() == 10 {
        return local_date_in_zone(year, month, day, 0, 0, 0, 0, offset_secs, true, zone);
    }
    let sep = bytes[10];
    if sep != b'T' && sep != b' ' && sep != b't' {
        return Err(format!("`{input}` is not an ISO date or date-time"));
    }
    if bytes.len() < 16 || bytes[13] != b':' {
        return Err(format!("`{input}` is not an ISO date-time"));
    }
    let hour = parse_part(11..13)?;
    let minute = parse_part(14..16)?;
    let mut i = 16;
    let mut second = 0;
    let mut millis = 0;
    if i < bytes.len() && bytes[i] == b':' {
        second = parse_part(i + 1..i + 3)?;
        i += 3;
        if i < bytes.len() && bytes[i] == b'.' {
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if end == start {
                return Err(format!("`{input}` has an empty fractional second"));
            }
            let frac = &s[start..end];
            let mut digits = frac.chars().take(3).collect::<String>();
            while digits.len() < 3 {
                digits.push('0');
            }
            millis = digits
                .parse::<i64>()
                .map_err(|_| format!("`{input}` has a bad fraction"))?;
            i = end;
        }
    }
    let mut offset = offset_secs;
    let mut explicit_offset = false;
    if i < bytes.len() {
        match bytes[i] {
            b'Z' | b'z' => {
                offset = 0;
                explicit_offset = true;
                i += 1;
            }
            b'+' | b'-' => {
                explicit_offset = true;
                let sign = if bytes[i] == b'+' { 1 } else { -1 };
                i += 1;
                if bytes.len() < i + 2 {
                    return Err(format!("`{input}` has a bad timezone offset"));
                }
                let oh = parse_part(i..i + 2)?;
                i += 2;
                let om = if i < bytes.len() && bytes[i] == b':' {
                    i += 1;
                    let m = parse_part(i..i + 2)?;
                    i += 2;
                    m
                } else if i + 2 <= bytes.len() && bytes[i].is_ascii_digit() {
                    let m = parse_part(i..i + 2)?;
                    i += 2;
                    m
                } else {
                    0
                };
                offset = sign * (oh * 3600 + om * 60) as i32;
            }
            _ => return Err(format!("`{input}` has trailing characters")),
        }
    }
    if i != bytes.len() {
        return Err(format!("`{input}` has trailing characters"));
    }
    let mut parsed = local_date_in_zone(
        year,
        month,
        day,
        hour,
        minute,
        second,
        millis,
        offset,
        false,
        if explicit_offset { None } else { zone },
    )?;
    parsed.explicit_offset = explicit_offset;
    Ok(parsed)
}

/// Parse a duration string such as `1d 2h`, `-30m`, `1M` or `2 weeks`.
/// Units: `y/year/years`, `M/month/months`, `w/week/weeks`, `d/day/days`, `h/hour/hours`,
/// `m/minute/minutes`, `s/second/seconds`, and `ms` for milliseconds. `M` (month) is case-sensitive
/// against `m` (minute).
pub fn parse_duration(input: &str) -> Result<DurationValue, String> {
    let s = input.trim();
    if s.is_empty() {
        return Ok(DurationValue::default());
    }
    let (sign, body) = match s.strip_prefix('-') {
        Some(rest) => (-1i64, rest),
        None => (1i64, s.strip_prefix('+').unwrap_or(s)),
    };
    let bytes = body.as_bytes();
    let mut i = 0;
    let mut months = 0i64;
    let mut millis = 0i64;
    let mut any = false;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let num_start = i;
        while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
            i += 1;
        }
        if i == num_start {
            return Err(format!("`{input}` is not a duration"));
        }
        let number_text = &body[num_start..i];
        let value: f64 = number_text
            .parse()
            .map_err(|_| format!("`{input}` is not a duration"))?;
        if !value.is_finite() {
            return Err(format!("`{input}` is not a duration"));
        }
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let unit_start = i;
        while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
            i += 1;
        }
        if i == unit_start {
            return Err(format!("`{input}` is missing a duration unit"));
        }
        let unit = &body[unit_start..i];
        any = true;
        match unit {
            "y" | "year" | "years" => {
                if value.fract() != 0.0 {
                    return Err("year values must be whole numbers".to_string());
                }
                months = months.saturating_add((value as i64).saturating_mul(12));
            }
            "M" | "month" | "months" => {
                if value.fract() != 0.0 {
                    return Err("month values must be whole numbers".to_string());
                }
                months = months.saturating_add(value as i64);
            }
            "w" | "week" | "weeks" => {
                millis = millis.saturating_add((value * 7.0 * 86_400_000.0).round() as i64)
            }
            "d" | "day" | "days" => {
                millis = millis.saturating_add((value * 86_400_000.0).round() as i64)
            }
            "h" | "hour" | "hours" => {
                millis = millis.saturating_add((value * 3_600_000.0).round() as i64)
            }
            "m" | "minute" | "minutes" => {
                millis = millis.saturating_add((value * 60_000.0).round() as i64)
            }
            "s" | "second" | "seconds" => {
                millis = millis.saturating_add((value * 1000.0).round() as i64)
            }
            "ms" | "millisecond" | "milliseconds" => {
                millis = millis.saturating_add(value.round() as i64)
            }
            other => return Err(format!("unknown duration unit `{other}`")),
        }
    }
    if !any {
        return Err(format!("`{input}` is not a duration"));
    }
    Ok(DurationValue {
        months: months.saturating_mul(sign),
        millis: millis.saturating_mul(sign),
    })
}

impl DurationValue {
    /// Total days; calendar months count as 30 days for this approximation (documented decision).
    pub fn total_days(&self) -> f64 {
        self.months as f64 * 30.0 + self.millis as f64 / 86_400_000.0
    }
    /// Total hours.
    pub fn total_hours(&self) -> f64 {
        self.total_days() * 24.0
    }
    /// Total minutes.
    pub fn total_minutes(&self) -> f64 {
        self.total_days() * 1440.0
    }
    /// Total seconds.
    pub fn total_seconds(&self) -> f64 {
        self.total_days() * 86_400.0
    }
    /// Total milliseconds.
    pub fn total_milliseconds(&self) -> f64 {
        self.total_days() * 86_400_000.0
    }
    /// Display text, e.g. `1d 2h` or `30m`.
    pub fn display(&self) -> String {
        if self.months == 0 && self.millis == 0 {
            return "0s".to_string();
        }
        let mut out = String::new();
        let sign = if self.months < 0 || self.millis < 0 {
            "-"
        } else {
            ""
        };
        out.push_str(sign);
        let mut months = self.months.abs();
        if months != 0 {
            let years = months / 12;
            months %= 12;
            if years != 0 {
                out.push_str(&format!("{years}y "));
            }
            if months != 0 {
                out.push_str(&format!("{months}M "));
            }
        }
        let mut ms = self.millis.unsigned_abs() as i128;
        let units = [
            (86_400_000i128, "d"),
            (3_600_000, "h"),
            (60_000, "m"),
            (1000, "s"),
            (1, "ms"),
        ];
        for (unit_ms, suffix) in units {
            if ms >= unit_ms {
                let n = ms / unit_ms;
                ms %= unit_ms;
                out.push_str(&format!("{n}{suffix} "));
            }
        }
        out.trim_end().to_string()
    }
}

// ---- regular expressions -----------------------------------------------------------------------

/// Longest regex pattern accepted, in characters (bounds compilation work).
pub const MAX_REGEX_PATTERN_CHARS: usize = 2_000;
/// Longest input string a regex method will examine, in characters (bounds work per match).
pub const MAX_REGEX_INPUT_CHARS: usize = 1_000_000;

/// Compile a JavaScript-style regex literal with the Rust `regex` crate. JavaScript lookaround and
/// backreferences are rejected with a clear message. `g` (global) is handled by the caller; `i`,
/// `m` and `s` map to the Rust flags; `u` is a no-op because Rust regexes are Unicode by default.
/// Unknown or duplicate flags are diagnosed instead of being silently ignored.
pub fn compile_js_regex(pattern: &str, flags: &str) -> Result<regex::Regex, String> {
    if pattern.chars().count() > MAX_REGEX_PATTERN_CHARS {
        return Err(format!(
            "regex pattern is longer than {MAX_REGEX_PATTERN_CHARS} characters"
        ));
    }
    let mut seen = [false; 5];
    for flag in flags.chars() {
        let slot = match flag {
            'g' => 0,
            'i' => 1,
            'm' => 2,
            's' => 3,
            'u' => 4,
            'y' | 'd' | 'v' => {
                return Err(format!(
                    "regex flag `{flag}` is not supported (supported flags: g, i, m, s, u)"
                ));
            }
            other => return Err(format!("unknown regex flag `{other}`")),
        };
        if seen[slot] {
            return Err(format!("duplicate regex flag `{flag}`"));
        }
        seen[slot] = true;
    }
    // Detect common unsupported JavaScript-only constructs for a clearer message.
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(next) = chars.next()
            && next.is_ascii_digit()
        {
            return Err("JavaScript regex backreferences (\\1) are not supported".to_string());
        }
    }
    if pattern.contains("(?=")
        || pattern.contains("(?!")
        || pattern.contains("(?<=")
        || pattern.contains("(?<!")
    {
        return Err("JavaScript regex lookaround is not supported".to_string());
    }
    let mut builder = regex::RegexBuilder::new(pattern);
    builder.case_insensitive(flags.contains('i'));
    builder.multi_line(flags.contains('m'));
    builder.dot_matches_new_line(flags.contains('s'));
    builder.size_limit(10 * 1024 * 1024);
    builder.dfa_size_limit(10 * 1024 * 1024);
    builder.build().map_err(|e| {
        let text = e.to_string();
        let first = text.lines().next().unwrap_or("");
        format!("invalid regular expression: {first}")
    })
}

/// Convert a JavaScript replacement string (`$1`, `$&`, `$$`, `${name}`) to the replacement syntax
/// understood by the Rust `regex` crate (`$1`, `${1}`, `$0`, `$$` -> literal `$`).
pub fn js_replacement_to_rust(replacement: &str) -> String {
    let mut out = String::with_capacity(replacement.len());
    let chars: Vec<char> = replacement.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '$' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        if i + 1 >= chars.len() {
            out.push('$');
            break;
        }
        match chars[i + 1] {
            '$' => {
                out.push_str("$$");
                i += 2;
            }
            '&' => {
                out.push_str("${0}");
                i += 2;
            }
            c if c.is_ascii_digit() => {
                let mut j = i + 1;
                let mut digits = String::new();
                while j < chars.len() && chars[j].is_ascii_digit() && digits.len() < 2 {
                    digits.push(chars[j]);
                    j += 1;
                }
                out.push_str(&format!("${{{digits}}}"));
                i = j;
            }
            '{' => {
                out.push('$');
                i += 1;
            }
            _ => {
                out.push('$');
                i += 1;
            }
        }
    }
    out
}

/// A guidance diagnostic for a value/expression error carrying no span.
pub fn span_of(expr_span: Span) -> Span {
    expr_span
}
