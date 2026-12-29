//! Calendar arithmetic, weekday names, `HH:MM` time-of-day parsing and recurrence (REQ-TASK-4).
//! A date has no time or zone, and a time is wall-clock `HH:MM` without a zone, so daylight-saving
//! changes cannot touch any of it.

use crate::contract::{Date, Every, Recurrence, Time, Unit, Weekday};

const WEEKDAYS: [Weekday; 7] = [
    Weekday::Monday,
    Weekday::Tuesday,
    Weekday::Wednesday,
    Weekday::Thursday,
    Weekday::Friday,
    Weekday::Saturday,
    Weekday::Sunday,
];

pub(crate) fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

pub(crate) fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        _ => 28,
    }
}

/// Days since 1970-01-01.
pub(crate) fn to_days(d: Date) -> i64 {
    let y = i64::from(d.year) - i64::from(d.month <= 2);
    let era = (if y >= 0 { y } else { y - 399 }) / 400;
    let yoe = y - era * 400;
    let mp = (i64::from(d.month) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(d.day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub(crate) fn from_days(days: i64) -> Date {
    let z = days + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u8;
    let year = (y + i64::from(month <= 2)) as i32;
    Date { year, month, day }
}

pub(crate) fn weekday(d: Date) -> Weekday {
    WEEKDAYS[(to_days(d) + 3).rem_euclid(7) as usize]
}

pub(crate) fn parse_date(text: &str) -> Option<Date> {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let digits = |r: std::ops::Range<usize>| -> Option<u32> {
        if b[r.clone()].iter().all(u8::is_ascii_digit) {
            text[r].parse().ok()
        } else {
            None
        }
    };
    let year = digits(0..4)? as i32;
    let month = digits(5..7)? as u8;
    let day = digits(8..10)? as u8;
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    Some(Date { year, month, day })
}

pub(crate) fn format_date(d: Date) -> String {
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

/// Parse exactly `HH:MM` (24-hour clock, two ASCII digits each).
pub(crate) fn parse_time(text: &str) -> Option<Time> {
    let b = text.as_bytes();
    if b.len() != 5 || b[2] != b':' {
        return None;
    }
    if ![b[0], b[1], b[3], b[4]].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let hour = (b[0] - b'0') * 10 + (b[1] - b'0');
    let minute = (b[3] - b'0') * 10 + (b[4] - b'0');
    if hour > 23 || minute > 59 {
        return None;
    }
    Some(Time { hour, minute })
}

pub(crate) fn format_time(t: Time) -> String {
    format!("{:02}:{:02}", t.hour, t.minute)
}

/// `d` plus `n` months, clamped to the end of the month.
pub(crate) fn add_months(d: Date, n: i64) -> Date {
    let total = i64::from(d.year) * 12 + i64::from(d.month) - 1 + n;
    let year = total.div_euclid(12) as i32;
    let month = (total.rem_euclid(12) + 1) as u8;
    Date {
        year,
        month,
        day: d.day.min(days_in_month(year, month)),
    }
}

fn clamp_day(year: i32, month: u8, day: u8) -> Date {
    Date {
        year,
        month,
        day: day.min(days_in_month(year, month)),
    }
}

/// The first date of the rule strictly after `anchor` (or after `completed_on` for `when done`).
pub(crate) fn next(rule: &Recurrence, anchor: Date, completed_on: Date) -> Date {
    let base = if rule.when_done { completed_on } else { anchor };
    match &rule.every {
        Every::Interval { n, unit } => {
            let n = i64::from(*n);
            match unit {
                Unit::Day => from_days(to_days(base) + n),
                Unit::Week => from_days(to_days(base) + 7 * n),
                Unit::Month => add_months(base, n),
                Unit::Year => add_months(base, 12 * n),
            }
        }
        Every::Weekdays(days) => {
            let mut cur = to_days(base);
            for _ in 0..8 {
                cur += 1;
                if days.contains(&weekday(from_days(cur))) {
                    return from_days(cur);
                }
            }
            from_days(to_days(base) + 1)
        }
        Every::MonthDay(day) => {
            let this = clamp_day(base.year, base.month, *day);
            if this > base {
                this
            } else {
                let n = add_months(
                    Date {
                        year: base.year,
                        month: base.month,
                        day: 1,
                    },
                    1,
                );
                clamp_day(n.year, n.month, *day)
            }
        }
        Every::LastDayOfMonth => {
            let last = Date {
                year: base.year,
                month: base.month,
                day: days_in_month(base.year, base.month),
            };
            if last > base {
                last
            } else {
                let n = add_months(
                    Date {
                        year: base.year,
                        month: base.month,
                        day: 1,
                    },
                    1,
                );
                Date {
                    year: n.year,
                    month: n.month,
                    day: days_in_month(n.year, n.month),
                }
            }
        }
    }
}

/// A weekday by full or abbreviated English name, case as written by the caller (the
/// recurrence parser lowercases first). Published for the `week_start` setting (Md 9a).
pub fn weekday_named(word: &str) -> Option<Weekday> {
    Some(match word {
        "monday" | "mon" => Weekday::Monday,
        "tuesday" | "tue" | "tues" => Weekday::Tuesday,
        "wednesday" | "wed" => Weekday::Wednesday,
        "thursday" | "thu" | "thur" | "thurs" => Weekday::Thursday,
        "friday" | "fri" => Weekday::Friday,
        "saturday" | "sat" => Weekday::Saturday,
        "sunday" | "sun" => Weekday::Sunday,
        _ => return None,
    })
}

/// Parse the text after 🔁 or `recurrence::`.
pub(crate) fn parse_rule(text: &str) -> Option<Recurrence> {
    let lower = text.trim().to_lowercase();
    let (body, when_done) = match lower.strip_suffix("when done") {
        Some(rest) => (rest.trim_end(), true),
        None => (lower.as_str(), false),
    };
    let rest = body.strip_prefix("every")?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let rest = rest.trim();
    if rest.is_empty() {
        return None;
    }
    let make = |every| Some(Recurrence { every, when_done });
    if rest == "weekday" || rest == "weekdays" {
        return make(Every::Weekdays(WEEKDAYS[..5].to_vec()));
    }
    if let Some(after) = rest.strip_prefix("month on the ") {
        let after = after.trim();
        if after == "last day" || after == "last" {
            return make(Every::LastDayOfMonth);
        }
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        let suffix = &after[digits..];
        if !matches!(suffix, "st" | "nd" | "rd" | "th") {
            return None;
        }
        let day: u8 = after[..digits].parse().ok()?;
        return if (1..=31).contains(&day) {
            make(Every::MonthDay(day))
        } else {
            None
        };
    }
    // `every [N] unit`
    let mut parts = rest.split_whitespace();
    let first = parts.next()?;
    let (n, unit_word) = match first.parse::<u32>() {
        Ok(n) => (n, parts.next()?),
        Err(_) => (1, first),
    };
    if parts.next().is_none() {
        let unit = match unit_word {
            "day" | "days" => Some(Unit::Day),
            "week" | "weeks" => Some(Unit::Week),
            "month" | "months" => Some(Unit::Month),
            "year" | "years" => Some(Unit::Year),
            _ => None,
        };
        if let Some(unit) = unit {
            return if n >= 1 {
                make(Every::Interval { n, unit })
            } else {
                None
            };
        }
    }
    // A list of weekday names.
    let normalized = rest.replace(',', " ");
    let mut days = Vec::new();
    for word in normalized.split_whitespace() {
        if word == "and" {
            continue;
        }
        let d = weekday_named(word)?;
        if !days.contains(&d) {
            days.push(d);
        }
    }
    if days.is_empty() {
        None
    } else {
        make(Every::Weekdays(days))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(year: i32, month: u8, day: u8) -> Date {
        Date { year, month, day }
    }

    #[test]
    fn days_round_trip_over_centuries() {
        for n in (-40_000..80_000).step_by(37) {
            assert_eq!(to_days(from_days(n)), n);
        }
        assert_eq!(to_days(d(1970, 1, 1)), 0);
        assert_eq!(from_days(10_000), d(1997, 5, 19));
    }

    #[test]
    fn weekdays_and_parsing() {
        assert_eq!(weekday(d(2026, 10, 12)), Weekday::Monday);
        assert_eq!(weekday(d(1970, 1, 1)), Weekday::Thursday);
        assert_eq!(parse_date("2028-02-29"), Some(d(2028, 2, 29)));
        assert_eq!(parse_date("2026-02-29"), None);
        assert_eq!(parse_date("2026-1-1"), None);
    }

    #[test]
    fn rules_parse_and_step() {
        let r = parse_rule("every month").expect("rule");
        assert_eq!(next(&r, d(2028, 1, 31), d(2028, 1, 31)), d(2028, 2, 29));
        let r = parse_rule("every month on the last day").expect("rule");
        assert_eq!(next(&r, d(2028, 2, 29), d(2028, 2, 29)), d(2028, 3, 31));
        let r = parse_rule("Every Monday, Wednesday and Friday").expect("rule");
        assert_eq!(
            r.every,
            Every::Weekdays(vec![Weekday::Monday, Weekday::Wednesday, Weekday::Friday])
        );
        assert!(parse_rule("every 0 days").is_none());
        assert!(parse_rule("daily").is_none());
        assert!(parse_rule("every month on the 32nd").is_none());
    }
}
