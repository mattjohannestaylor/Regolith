//! Calendar helpers shared by daily notes and templates: Moment-style date formatting and parsing,
//! plus the pure daily-note, template and folder-page functions of the contract (REQ-DAILY, REQ-TPL,
//! REQ-FOLD). Month and day names are English for now (see the interface notes).

use regolith_markdown_syntax::{ByteRange, scan};

use crate::contract::{
    CivilDate, CivilDateTime, DailySettings, DayDirection, TemplateContext, VaultError, VaultPath,
};

const MONTHS: [&str; 12] = [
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
const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// Whether `year` is a leap year in the Gregorian calendar.
pub(crate) fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Days in a month, or 0 for a month outside 1 to 12.
pub(crate) fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Whether the date exists.
pub(crate) fn is_valid(date: CivilDate) -> bool {
    date.month >= 1
        && date.month <= 12
        && date.day >= 1
        && date.day <= days_in_month(date.year, date.month)
}

/// Days since 1970-01-01 (Howard Hinnant's algorithm).
fn days_from_civil(date: CivilDate) -> i64 {
    let y = i64::from(date.year) - i64::from(date.month <= 2);
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400;
    let m = i64::from(date.month);
    let d = i64::from(date.day);
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Day of the week, 0 for Sunday.
pub(crate) fn weekday(date: CivilDate) -> usize {
    let days = days_from_civil(date);
    (days + 4).rem_euclid(7) as usize
}

fn day_of_year(date: CivilDate) -> u32 {
    let mut n = 0u32;
    for m in 1..date.month {
        n += u32::from(days_in_month(date.year, m));
    }
    n + u32::from(date.day)
}

fn pad(n: i64, width: usize) -> String {
    format!("{n:0width$}")
}

/// One piece of a parsed format.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    Literal(String),
    Token(&'static str),
}

const TOKENS: [&str; 30] = [
    "YYYY", "YY", "MMMM", "MMM", "MM", "M", "DDDD", "DDD", "DD", "D", "dddd", "ddd", "dd", "d",
    "HH", "H", "hh", "h", "mm", "m", "ss", "s", "A", "a", "Y", "Do", "Mo", "ZZ", "Z", "SSS",
];

/// Split a Moment-style format into tokens and literals. `[text]` is literal; unknown characters
/// are literal.
fn pieces(format: &str) -> Vec<Piece> {
    let chars: Vec<char> = format.chars().collect();
    let mut out: Vec<Piece> = Vec::new();
    let mut i = 0;
    let push_lit = |out: &mut Vec<Piece>, s: &str| {
        if let Some(Piece::Literal(last)) = out.last_mut() {
            last.push_str(s);
        } else {
            out.push(Piece::Literal(s.to_string()));
        }
    };
    while i < chars.len() {
        if chars[i] == '['
            && let Some(close) = chars[i + 1..].iter().position(|&c| c == ']')
        {
            let lit: String = chars[i + 1..i + 1 + close].iter().collect();
            push_lit(&mut out, &lit);
            i += close + 2;
            continue;
        }
        let rest: String = chars[i..].iter().collect();
        let mut matched = None;
        // Longest token first: TOKENS is ordered so that longer spellings of a letter come first,
        // except for the special two-letter ones, which are tried before their one-letter prefix.
        let mut best_len = 0;
        for tok in TOKENS {
            if rest.starts_with(tok) && tok.len() > best_len {
                best_len = tok.len();
                matched = Some(tok);
            }
        }
        match matched {
            Some(tok) => {
                out.push(Piece::Token(tok));
                i += tok.chars().count();
            }
            None => {
                let c = chars[i].to_string();
                push_lit(&mut out, &c);
                i += 1;
            }
        }
    }
    out
}

/// Format a date, and optionally a time, with a Moment-style format.
pub(crate) fn format_moment(format: &str, date: CivilDate, time: Option<(u8, u8, u8)>) -> String {
    let (h, mi, s) = time.unwrap_or((0, 0, 0));
    let wd = weekday(date);
    let mut out = String::new();
    for piece in pieces(format) {
        match piece {
            Piece::Literal(l) => out.push_str(&l),
            Piece::Token(t) => {
                let text = match t {
                    "YYYY" => pad(i64::from(date.year), 4),
                    "YY" => pad(i64::from(date.year).rem_euclid(100), 2),
                    "Y" => date.year.to_string(),
                    "MMMM" => MONTHS[usize::from(date.month.clamp(1, 12)) - 1].to_string(),
                    "MMM" => MONTHS[usize::from(date.month.clamp(1, 12)) - 1][..3].to_string(),
                    "MM" => pad(i64::from(date.month), 2),
                    "M" => date.month.to_string(),
                    "Mo" => ordinal(u32::from(date.month)),
                    "DDDD" => pad(i64::from(day_of_year(date)), 3),
                    "DDD" => day_of_year(date).to_string(),
                    "DD" => pad(i64::from(date.day), 2),
                    "D" => date.day.to_string(),
                    "Do" => ordinal(u32::from(date.day)),
                    "dddd" => DAYS[wd].to_string(),
                    "ddd" => DAYS[wd][..3].to_string(),
                    "dd" => DAYS[wd][..2].to_string(),
                    "d" => wd.to_string(),
                    "HH" => pad(i64::from(h), 2),
                    "H" => h.to_string(),
                    "hh" => pad(i64::from(hour12(h)), 2),
                    "h" => hour12(h).to_string(),
                    "mm" => pad(i64::from(mi), 2),
                    "m" => mi.to_string(),
                    "ss" => pad(i64::from(s), 2),
                    "s" => s.to_string(),
                    "A" => (if h < 12 { "AM" } else { "PM" }).to_string(),
                    "a" => (if h < 12 { "am" } else { "pm" }).to_string(),
                    "SSS" => "000".to_string(),
                    "ZZ" => "+0000".to_string(),
                    "Z" => "+00:00".to_string(),
                    other => other.to_string(),
                };
                out.push_str(&text);
            }
        }
    }
    out
}

fn hour12(h: u8) -> u8 {
    match h % 12 {
        0 => 12,
        n => n,
    }
}

fn ordinal(n: u32) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// Parse text against a format. Returns the date when year, month and day can all be read.
fn parse_moment(format: &str, text: &str) -> Option<CivilDate> {
    let mut year: Option<i32> = None;
    let mut month: Option<u8> = None;
    let mut day: Option<u8> = None;
    let mut rest = text;
    for piece in pieces(format) {
        match piece {
            Piece::Literal(l) => {
                rest = rest.strip_prefix(l.as_str())?;
            }
            Piece::Token(t) => match t {
                "YYYY" => {
                    let (n, r) = take_digits(rest, 4, 4)?;
                    year = Some(n as i32);
                    rest = r;
                }
                "YY" => {
                    let (n, r) = take_digits(rest, 2, 2)?;
                    year = Some(if n > 68 {
                        1900 + n as i32
                    } else {
                        2000 + n as i32
                    });
                    rest = r;
                }
                "MM" => {
                    let (n, r) = take_digits(rest, 2, 2)?;
                    month = Some(n as u8);
                    rest = r;
                }
                "M" => {
                    let (n, r) = take_digits(rest, 1, 2)?;
                    month = Some(n as u8);
                    rest = r;
                }
                "MMMM" | "MMM" => {
                    let mut found = None;
                    for (i, name) in MONTHS.iter().enumerate() {
                        let candidate = if t == "MMMM" { *name } else { &name[..3] };
                        if rest.starts_with(candidate) {
                            found = Some((i as u8 + 1, candidate.len()));
                            break;
                        }
                    }
                    let (m, len) = found?;
                    month = Some(m);
                    rest = &rest[len..];
                }
                "DD" => {
                    let (n, r) = take_digits(rest, 2, 2)?;
                    day = Some(n as u8);
                    rest = r;
                }
                "D" => {
                    let (n, r) = take_digits(rest, 1, 2)?;
                    day = Some(n as u8);
                    rest = r;
                }
                "dddd" | "ddd" => {
                    let mut found = None;
                    for name in DAYS {
                        let candidate = if t == "dddd" { name } else { &name[..3] };
                        if rest.starts_with(candidate) {
                            found = Some(candidate.len());
                            break;
                        }
                    }
                    rest = &rest[found?..];
                }
                _ => return None,
            },
        }
    }
    if !rest.is_empty() {
        return None;
    }
    let date = CivilDate {
        year: year?,
        month: month?,
        day: day?,
    };
    if is_valid(date) { Some(date) } else { None }
}

fn take_digits(text: &str, min: usize, max: usize) -> Option<(u32, &str)> {
    let n = text
        .bytes()
        .take(max)
        .take_while(u8::is_ascii_digit)
        .count();
    if n < min {
        return None;
    }
    let value: u32 = text[..n].parse().ok()?;
    Some((value, &text[n..]))
}

/// Path of the daily note for `date` (REQ-DAILY-1).
pub(crate) fn daily_path(
    settings: &DailySettings,
    date: CivilDate,
) -> Result<VaultPath, VaultError> {
    if !is_valid(date) {
        return Err(VaultError::InvalidPath(format!(
            "{}-{:02}-{:02}",
            date.year, date.month, date.day
        )));
    }
    let name = format_moment(&settings.format, date, None);
    let folder = settings.folder.trim_matches('/');
    let full = if folder.is_empty() {
        format!("{name}.md")
    } else {
        format!("{folder}/{name}.md")
    };
    VaultPath::new(&full)
}

/// The Gregorian date `days` after 1970-01-01 (the inverse of [`days_from_civil`]).
fn civil_from_days(days: i64) -> CivilDate {
    let z = days + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    CivilDate {
        year: year as i32,
        month: month as u8,
        day: day as u8,
    }
}

/// The ISO week year and week number (1–53) containing `date`. ISO weeks start on Monday and week 1 is the one
/// containing 4 January, so the days at the turn of the year can belong to the neighbouring ISO year.
pub(crate) fn iso_week(date: CivilDate) -> (i32, u32) {
    if !is_valid(date) {
        return (date.year, 0);
    }
    let iso_dow = |d| {
        let w = weekday(d);
        if w == 0 { 7 } else { w as i64 } // Monday 1 … Sunday 7
    };
    let days = days_from_civil(date);
    // The ISO year is the year of the Thursday in this week.
    let iso_year = civil_from_days(days + 4 - iso_dow(date)).year;
    let jan4 = CivilDate {
        year: iso_year,
        month: 1,
        day: 4,
    };
    let week1_monday = days_from_civil(jan4) - iso_dow(jan4) + 1;
    let monday = days - iso_dow(date) + 1;
    (iso_year, ((monday - week1_monday) / 7 + 1) as u32)
}

/// Path of the weekly note for the ISO week containing `date` (item 15). Pure.
pub(crate) fn weekly_path(date: CivilDate) -> Result<VaultPath, VaultError> {
    if !is_valid(date) {
        return Err(VaultError::InvalidPath(format!(
            "{}-{:02}-{:02}",
            date.year, date.month, date.day
        )));
    }
    let (year, week) = iso_week(date);
    VaultPath::new(&format!("Weekly/{year}-W{week:02}.md"))
}

/// Path of the monthly note for the calendar month containing `date`, named `YYYY-MM.md` under `Monthly/`
/// (D151, item 11). Pure.
pub(crate) fn monthly_path(date: CivilDate) -> Result<VaultPath, VaultError> {
    if !is_valid(date) {
        return Err(VaultError::InvalidPath(format!(
            "{}-{:02}-{:02}",
            date.year, date.month, date.day
        )));
    }
    VaultPath::new(&format!("Monthly/{:04}-{:02}.md", date.year, date.month))
}

/// The date a path means, or `None` (REQ-DAILY-4).
pub(crate) fn parse_daily(settings: &DailySettings, path: &VaultPath) -> Option<CivilDate> {
    let folder = settings.folder.trim_matches('/');
    let mut rest = path.as_str();
    if !folder.is_empty() {
        rest = rest.strip_prefix(folder)?.strip_prefix('/')?;
    }
    let rest = rest.strip_suffix(".md")?;
    let date = parse_moment(&settings.format, rest)?;
    // The round trip rules out spellings that parse but are not what the format writes.
    match daily_path(settings, date) {
        Ok(back) if back == *path => Some(date),
        _ => None,
    }
}

/// The nearest existing daily note strictly before or after `from` (REQ-DAILY-2).
pub(crate) fn neighbour(
    settings: &DailySettings,
    existing: &[VaultPath],
    from: CivilDate,
    direction: DayDirection,
) -> Option<VaultPath> {
    let mut best: Option<(CivilDate, &VaultPath)> = None;
    for path in existing {
        let Some(date) = parse_daily(settings, path) else {
            continue;
        };
        let wanted = match direction {
            DayDirection::Previous => date < from,
            DayDirection::Next => date > from,
        };
        if !wanted {
            continue;
        }
        let better = match (&best, direction) {
            (None, _) => true,
            (Some((b, _)), DayDirection::Previous) => date > *b,
            (Some((b, _)), DayDirection::Next) => date < *b,
        };
        if better {
            best = Some((date, path));
        }
    }
    best.map(|(_, p)| p.clone())
}

/// Expand template variables in one pass (REQ-TPL-2).
pub(crate) fn expand(template: &str, ctx: &TemplateContext) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let inner = &after[..end];
        if inner.contains("{{") {
            // A nested opener: this one is plain text; look again from the next character.
            out.push('{');
            rest = &rest[start + 1..];
            continue;
        }
        match expand_one(inner, ctx) {
            Some(text) => out.push_str(&text),
            None => {
                out.push_str("{{");
                out.push_str(inner);
                out.push_str("}}");
            }
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

fn expand_one(inner: &str, ctx: &TemplateContext) -> Option<String> {
    let (name, format) = match inner.find(':') {
        Some(i) => (&inner[..i], Some(&inner[i + 1..])),
        None => (inner, None),
    };
    let CivilDateTime {
        date,
        hour,
        minute,
        second,
    } = ctx.now;
    match (name, format) {
        ("title", None) => Some(ctx.title.clone()),
        ("date", None) => Some(format_moment("YYYY-MM-DD", date, None)),
        ("date", Some(f)) => Some(format_moment(f, date, Some((hour, minute, second)))),
        ("time", None) => Some(format_moment("HH:mm", date, Some((hour, minute, second)))),
        ("time", Some(f)) => Some(format_moment(f, date, Some((hour, minute, second)))),
        _ => None,
    }
}

/// Edits that add the template's missing frontmatter keys to `note` (REQ-TPL-4).
pub(crate) fn merge_frontmatter(note: &str, template: &str) -> Vec<(ByteRange, String)> {
    let template_scan = scan(template);
    let Some(template_fm) = template_scan.frontmatter else {
        return Vec::new();
    };
    let note_scan = scan(note);
    let existing: Vec<String> = note_scan
        .frontmatter
        .as_ref()
        .map(|f| f.properties.iter().map(|p| p.key.clone()).collect())
        .unwrap_or_default();
    let missing: Vec<&str> = template_fm
        .properties
        .iter()
        .filter(|p| !existing.contains(&p.key))
        .map(|p| &template[p.lines.clone()])
        .collect();
    if missing.is_empty() {
        return Vec::new();
    }
    let eol = if note.contains("\r\n") { "\r\n" } else { "\n" };
    let joined = missing.join(eol);
    match note_scan.frontmatter {
        Some(fm) => match fm.properties.last() {
            Some(last) => {
                let at = last.lines.end;
                vec![(at..at, format!("{eol}{joined}"))]
            }
            None => {
                let after_open = note[fm.range.start..]
                    .find('\n')
                    .map_or(fm.range.end, |i| fm.range.start + i + 1);
                vec![(after_open..after_open, format!("{joined}{eol}"))]
            }
        },
        None => vec![(0..0, format!("---{eol}{joined}{eol}---{eol}"))],
    }
}

/// The folder page by convention (REQ-FOLD-1).
pub(crate) fn find_folder_page(
    files: &[VaultPath],
    folder: &VaultPath,
    conventions: &[String],
) -> Option<VaultPath> {
    let defaults = ["index.md", "README.md", "_index.md"];
    let names: Vec<String> = if conventions.is_empty() {
        defaults.iter().map(|s| s.to_string()).collect()
    } else {
        conventions.to_vec()
    };
    let prefix = format!("{}/", folder.as_str());
    let find = |name: &str| -> Option<VaultPath> {
        let wanted = format!("{prefix}{name}");
        files
            .iter()
            .find(|f| f.as_str() == wanted)
            .or_else(|| {
                files
                    .iter()
                    .find(|f| f.as_str().to_lowercase() == wanted.to_lowercase())
            })
            .cloned()
    };
    for name in &names {
        if let Some(found) = find(name) {
            return Some(found);
        }
    }
    find(&format!("{}.md", folder.file_name()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(year: i32, month: u8, day: u8) -> CivilDate {
        CivilDate { year, month, day }
    }

    #[test]
    fn weekdays_match_the_calendar() {
        assert_eq!(weekday(d(2026, 10, 12)), 1);
        assert_eq!(weekday(d(1970, 1, 1)), 4);
        assert_eq!(weekday(d(2000, 2, 29)), 2);
    }

    #[test]
    fn formats_and_parses_round_trip() {
        let f = "dddd, MMMM D, YYYY";
        let text = format_moment(f, d(2026, 10, 12), None);
        assert_eq!(text, "Monday, October 12, 2026");
        assert_eq!(parse_moment(f, &text), Some(d(2026, 10, 12)));
    }

    #[test]
    fn invalid_dates_do_not_parse() {
        assert_eq!(parse_moment("YYYY-MM-DD", "2026-02-30"), None);
        assert_eq!(parse_moment("YYYY-MM-DD", "2026-13-01"), None);
    }

    #[test]
    fn bracketed_text_is_literal() {
        assert_eq!(
            format_moment("[Today is] dddd", d(2026, 10, 12), None),
            "Today is Monday"
        );
    }

    #[test]
    fn weekly_notes_use_iso_week_numbers_at_the_year_boundary() {
        // 2026-01-01 is a Thursday, so it is in ISO week 1 of 2026.
        assert_eq!(iso_week(d(2026, 1, 1)), (2026, 1));
        assert_eq!(
            weekly_path(d(2026, 1, 1)).unwrap().as_str(),
            "Weekly/2026-W01.md"
        );
        // Monday and Sunday of the same ISO week share a note.
        assert_eq!(
            weekly_path(d(2026, 11, 23)).unwrap(),
            weekly_path(d(2026, 11, 29)).unwrap()
        );
        assert_eq!(
            weekly_path(d(2026, 11, 23)).unwrap().as_str(),
            "Weekly/2026-W48.md"
        );
        // 2027-01-01 is a Friday but belongs to ISO week 53 of 2026.
        assert_eq!(iso_week(d(2027, 1, 1)), (2026, 53));
        assert_eq!(
            weekly_path(d(2027, 1, 1)).unwrap().as_str(),
            "Weekly/2026-W53.md"
        );
        assert!(weekly_path(d(2026, 2, 30)).is_err());
    }
}
