//! Dates of query blocks (6.18.7, REQ-QRY-4): ISO dates and the relative forms, resolved once per
//! evaluation from one clock reading, in the local time zone, with the week start of the locale.

use regolith_markdown_tasks::{Date, Weekday};

/// The one reading of the clock an evaluation uses (REQ-QRY-4, REQ-QRY-8). A query result is a
/// pure function of the query, the index version and this value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    /// Today's date in the local time zone.
    pub today: Date,
    /// The current instant, seconds since the Unix epoch.
    pub now_secs: i64,
    /// Local time zone: seconds east of UTC at `now_secs`.
    pub utc_offset_secs: i32,
    /// The first day of the week of the locale (D58).
    pub week_start: Weekday,
}

impl Clock {
    /// A clock from an instant and the local offset; `today` follows from them.
    pub fn from_unix(now_secs: i64, utc_offset_secs: i32, week_start: Weekday) -> Clock {
        let days = (now_secs + i64::from(utc_offset_secs)).div_euclid(86_400);
        Clock {
            today: date_from_days(days),
            now_secs,
            utc_offset_secs,
            week_start,
        }
    }

    /// The local date of an instant.
    pub fn local_date(&self, secs: i64) -> Date {
        date_from_days((secs + i64::from(self.utc_offset_secs)).div_euclid(86_400))
    }

    /// The instant the local day `d` starts.
    pub fn start_of_day(&self, d: Date) -> i64 {
        days_from_date(d) * 86_400 - i64::from(self.utc_offset_secs)
    }
}

/// Days since 1970-01-01 of a civil date (proleptic Gregorian).
pub fn days_from_date(d: Date) -> i64 {
    let y = i64::from(d.year) - i64::from(d.month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(d.month);
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(d.day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date `days` after 1970-01-01.
pub fn date_from_days(days: i64) -> Date {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u8;
    let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
    Date { year, month, day }
}

/// Days in a month.
pub fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
            if leap { 29 } else { 28 }
        }
    }
}

/// `d` moved by `months` (negative goes back); a day past the end of the month is clamped
/// (January 31 plus one month is the last day of February).
pub fn add_months(d: Date, months: i64) -> Date {
    let total = i64::from(d.year) * 12 + i64::from(d.month) - 1 + months;
    let year = total.div_euclid(12) as i32;
    let month = (total.rem_euclid(12) + 1) as u8;
    Date {
        year,
        month,
        day: d.day.min(days_in_month(year, month)),
    }
}

fn weekday_index(w: Weekday) -> i64 {
    match w {
        Weekday::Monday => 0,
        Weekday::Tuesday => 1,
        Weekday::Wednesday => 2,
        Weekday::Thursday => 3,
        Weekday::Friday => 4,
        Weekday::Saturday => 5,
        Weekday::Sunday => 6,
    }
}

/// What a date expression starts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    /// An ISO date.
    Absolute(Date),
    /// `today`.
    Today,
    /// `tomorrow`.
    Tomorrow,
    /// `yesterday`.
    Yesterday,
    /// `now`: the instant, not only the day.
    Now,
    /// `start_of_week`.
    StartOfWeek,
    /// `end_of_week`.
    EndOfWeek,
    /// `start_of_month`.
    StartOfMonth,
    /// `end_of_month`.
    EndOfMonth,
    /// `start_of_year`.
    StartOfYear,
    /// `end_of_year`.
    EndOfYear,
}

/// The unit of an offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OffsetUnit {
    /// `d`
    Day,
    /// `w`
    Week,
    /// `m`
    Month,
    /// `y`
    Year,
}

/// A date as written in a query: an anchor and an optional offset (`today+7d`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DateExpr {
    /// The start.
    pub anchor: Anchor,
    /// Signed count and unit.
    pub offset: Option<(i64, OffsetUnit)>,
}

/// A date expression resolved against a clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolved {
    /// A day.
    Day(Date),
    /// An instant, seconds since the Unix epoch (`now`).
    Instant(i64),
}

/// Parse `2026-10-29`, `today`, `today+7d`, `start_of_month-1m`, and the other forms. The error is
/// a short message for the user.
pub fn parse_date_expr(text: &str) -> Result<DateExpr, String> {
    let s = text.trim();
    if s.is_empty() {
        return Err("a date is empty".to_string());
    }
    if s.as_bytes()[0].is_ascii_digit() {
        return match Date::parse(s) {
            Some(d) => Ok(DateExpr {
                anchor: Anchor::Absolute(d),
                offset: None,
            }),
            None => Err(format!("`{s}` is not a date; write it as YYYY-MM-DD")),
        };
    }
    let word_end = s
        .find(|c: char| !(c.is_ascii_alphabetic() || c == '_'))
        .unwrap_or(s.len());
    let word = s[..word_end].to_ascii_lowercase();
    let anchor = match word.as_str() {
        "today" => Anchor::Today,
        "tomorrow" => Anchor::Tomorrow,
        "yesterday" => Anchor::Yesterday,
        "now" => Anchor::Now,
        "start_of_week" => Anchor::StartOfWeek,
        "end_of_week" => Anchor::EndOfWeek,
        "start_of_month" => Anchor::StartOfMonth,
        "end_of_month" => Anchor::EndOfMonth,
        "start_of_year" => Anchor::StartOfYear,
        "end_of_year" => Anchor::EndOfYear,
        _ => {
            return Err(format!(
                "`{word}` is not a date; use YYYY-MM-DD, today, tomorrow, yesterday, now, or start_of_ and end_of_ week, month, year"
            ));
        }
    };
    let rest = s[word_end..].trim();
    if rest.is_empty() {
        return Ok(DateExpr {
            anchor,
            offset: None,
        });
    }
    let (sign, body) = match rest.as_bytes()[0] {
        b'+' => (1i64, &rest[1..]),
        b'-' => (-1i64, &rest[1..]),
        _ => return Err(format!("expected + or - after `{word}`, as in {word}+7d")),
    };
    let body = body.trim();
    let unit_char = body
        .chars()
        .last()
        .ok_or_else(|| "an offset needs a number and a unit: d, w, m or y".to_string())?;
    let unit = match unit_char.to_ascii_lowercase() {
        'd' => OffsetUnit::Day,
        'w' => OffsetUnit::Week,
        'm' => OffsetUnit::Month,
        'y' => OffsetUnit::Year,
        _ => {
            return Err(format!(
                "`{unit_char}` is not an offset unit; use d, w, m or y"
            ));
        }
    };
    let digits = body[..body.len() - unit_char.len_utf8()].trim();
    if digits.is_empty() || digits.len() > 6 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err("an offset needs a whole number before its unit, as in +7d".to_string());
    }
    let n: i64 = digits
        .parse()
        .map_err(|_| "the offset is too large".to_string())?;
    Ok(DateExpr {
        anchor,
        offset: Some((sign * n, unit)),
    })
}

fn shift(d: Date, n: i64, unit: OffsetUnit) -> Date {
    match unit {
        OffsetUnit::Day => d.add_days(n),
        OffsetUnit::Week => d.add_days(n * 7),
        OffsetUnit::Month => add_months(d, n),
        OffsetUnit::Year => add_months(d, n * 12),
    }
}

fn anchor_day(a: Anchor, clock: &Clock) -> Date {
    let t = clock.today;
    match a {
        Anchor::Absolute(d) => d,
        Anchor::Today | Anchor::Now => t,
        Anchor::Tomorrow => t.add_days(1),
        Anchor::Yesterday => t.add_days(-1),
        Anchor::StartOfWeek | Anchor::EndOfWeek => {
            let back = (weekday_index(t.weekday()) - weekday_index(clock.week_start)).rem_euclid(7);
            let start = t.add_days(-back);
            if a == Anchor::StartOfWeek {
                start
            } else {
                start.add_days(6)
            }
        }
        Anchor::StartOfMonth => Date { day: 1, ..t },
        Anchor::EndOfMonth => Date {
            day: days_in_month(t.year, t.month),
            ..t
        },
        Anchor::StartOfYear => Date {
            month: 1,
            day: 1,
            ..t
        },
        Anchor::EndOfYear => Date {
            month: 12,
            day: 31,
            ..t
        },
    }
}

/// The day an expression means. `now` means today here; use [`resolve`] to keep the instant.
pub fn resolve_day(e: &DateExpr, clock: &Clock) -> Date {
    let d = anchor_day(e.anchor, clock);
    match e.offset {
        Some((n, unit)) => shift(d, n, unit),
        None => d,
    }
}

/// Resolve against the clock: a day, or for `now` an instant.
pub fn resolve(e: &DateExpr, clock: &Clock) -> Resolved {
    if e.anchor != Anchor::Now {
        return Resolved::Day(resolve_day(e, clock));
    }
    let local = clock.now_secs + i64::from(clock.utc_offset_secs);
    let time_of_day = local.rem_euclid(86_400);
    let day = resolve_day(e, clock);
    Resolved::Instant(days_from_date(day) * 86_400 + time_of_day - i64::from(clock.utc_offset_secs))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u8, day: u8) -> Date {
        Date {
            year: y,
            month: m,
            day,
        }
    }

    /// 2026-10-29 is a Thursday.
    fn clock(week_start: Weekday) -> Clock {
        Clock::from_unix(
            days_from_date(d(2026, 10, 29)) * 86_400 + 12 * 3600,
            0,
            week_start,
        )
    }

    fn day(text: &str, c: &Clock) -> Date {
        resolve_day(
            &parse_date_expr(text).unwrap_or_else(|e| panic!("{text}: {e}")),
            c,
        )
    }

    #[test]
    fn civil_conversions_round_trip_and_match_known_days() {
        assert_eq!(days_from_date(d(1970, 1, 1)), 0);
        assert_eq!(days_from_date(d(2000, 3, 1)), 11_017);
        assert_eq!(date_from_days(19_782), d(2024, 2, 29));
        for days in (-800_000..800_000).step_by(997) {
            assert_eq!(days_from_date(date_from_days(days)), days);
        }
        assert_eq!(d(2026, 10, 29).weekday(), Weekday::Thursday);
    }

    #[test]
    fn the_clock_derives_today_from_the_instant_and_the_offset() {
        let c = Clock::from_unix(
            days_from_date(d(2026, 10, 29)) * 86_400 + 23 * 3600,
            2 * 3600,
            Weekday::Monday,
        );
        assert_eq!(
            c.today,
            d(2026, 10, 30),
            "23:00 UTC is already tomorrow at +02:00"
        );
        let c = Clock::from_unix(
            days_from_date(d(2026, 10, 29)) * 86_400 + 1800,
            -5 * 3600,
            Weekday::Monday,
        );
        assert_eq!(c.today, d(2026, 10, 28));
        assert_eq!(
            c.start_of_day(d(2026, 10, 28)),
            days_from_date(d(2026, 10, 28)) * 86_400 + 5 * 3600
        );
        assert_eq!(c.local_date(c.now_secs), c.today);
    }

    #[test]
    fn the_relative_forms_of_the_specification_resolve() {
        let c = clock(Weekday::Monday);
        assert_eq!(day("2026-10-29", &c), d(2026, 10, 29));
        assert_eq!(day("today", &c), d(2026, 10, 29));
        assert_eq!(day("tomorrow", &c), d(2026, 10, 30));
        assert_eq!(day("yesterday", &c), d(2026, 10, 28));
        assert_eq!(day("now", &c), d(2026, 10, 29));
        assert_eq!(day("today+7d", &c), d(2026, 11, 5));
        assert_eq!(day("today-2w", &c), d(2026, 10, 15));
        assert_eq!(day("today+1m", &c), d(2026, 11, 29));
        assert_eq!(day("today+1y", &c), d(2027, 10, 29));
        assert_eq!(day("TODAY + 7D", &c), d(2026, 11, 5));
        assert_eq!(day("start_of_month", &c), d(2026, 10, 1));
        assert_eq!(day("end_of_month", &c), d(2026, 10, 31));
        assert_eq!(day("start_of_year", &c), d(2026, 1, 1));
        assert_eq!(day("end_of_year", &c), d(2026, 12, 31));
        assert_eq!(day("start_of_month-1m", &c), d(2026, 9, 1));
        assert_eq!(day("end_of_month+1d", &c), d(2026, 11, 1));
    }

    #[test]
    fn the_week_starts_where_the_locale_says() {
        assert_eq!(
            day("start_of_week", &clock(Weekday::Monday)),
            d(2026, 10, 26)
        );
        assert_eq!(day("end_of_week", &clock(Weekday::Monday)), d(2026, 11, 1));
        assert_eq!(
            day("start_of_week", &clock(Weekday::Sunday)),
            d(2026, 10, 25)
        );
        assert_eq!(day("end_of_week", &clock(Weekday::Sunday)), d(2026, 10, 31));
        assert_eq!(
            day("start_of_week", &clock(Weekday::Thursday)),
            d(2026, 10, 29)
        );
        assert_eq!(
            day("end_of_week", &clock(Weekday::Friday)),
            d(2026, 10, 29),
            "Thursday is the last day of a week that starts on Friday"
        );
    }

    #[test]
    fn month_arithmetic_clamps_and_crosses_years() {
        assert_eq!(add_months(d(2026, 1, 31), 1), d(2026, 2, 28));
        assert_eq!(add_months(d(2024, 1, 31), 1), d(2024, 2, 29));
        assert_eq!(add_months(d(2026, 12, 15), 1), d(2027, 1, 15));
        assert_eq!(add_months(d(2026, 1, 15), -1), d(2025, 12, 15));
        assert_eq!(add_months(d(2026, 3, 31), -1), d(2026, 2, 28));
        assert_eq!(add_months(d(2024, 2, 29), 12), d(2025, 2, 28));
        assert_eq!(days_in_month(1900, 2), 28);
        assert_eq!(days_in_month(2000, 2), 29);
    }

    #[test]
    fn now_keeps_the_instant_and_offsets_apply_to_its_day() {
        let c = clock(Weekday::Monday);
        assert_eq!(
            resolve(&parse_date_expr("now").expect("now"), &c),
            Resolved::Instant(c.now_secs)
        );
        assert_eq!(
            resolve(&parse_date_expr("now+1d").expect("now"), &c),
            Resolved::Instant(c.now_secs + 86_400)
        );
        assert_eq!(
            resolve(&parse_date_expr("today").expect("today"), &c),
            Resolved::Day(d(2026, 10, 29))
        );
    }

    #[test]
    fn bad_dates_say_what_is_wrong() {
        for bad in [
            "",
            "soon",
            "2026-13-01",
            "2026-02-30",
            "26-10-29",
            "today+",
            "today+d",
            "today+7",
            "today+7x",
            "today 7d",
            "today+-7d",
            "today+1e3d",
            "today+9999999d",
            "start_of_decade",
        ] {
            assert!(parse_date_expr(bad).is_err(), "{bad:?}");
        }
        assert!(
            parse_date_expr("2026-13-01")
                .expect_err("month")
                .contains("YYYY-MM-DD")
        );
        assert!(
            parse_date_expr("soon")
                .expect_err("word")
                .contains("tomorrow")
        );
    }
}
