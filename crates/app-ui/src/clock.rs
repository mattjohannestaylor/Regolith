//! The window's clock for the workspace (REQ-DAILY-2: "today" is asked for each time and never cached). Pure
//! conversion plus a system-time reader, so the conversion is tested without a window.
//!
//! [`SystemClock`] reads the local time with `jiff`, the crate the log already uses (REQ-DAILY-2: the local day, so
//! midnight rollover and time zone changes behave). [`civil_from_unix`] is the pure UTC conversion, kept for tests.

use regolith_markdown_blocks::query::Clock as QueryClock;
use regolith_markdown_tasks::Weekday;
use regolith_markdown_vault_core::{CivilDate, CivilDateTime};
use regolith_markdown_workspace::Clock;

/// The civil date and time (UTC) of a Unix time in seconds, for any `i64` the calendar can hold.
pub fn civil_from_unix(seconds: i64) -> CivilDateTime {
    let days = seconds.div_euclid(86_400);
    let second_of_day = seconds.rem_euclid(86_400);
    // Days since 0000-03-01, then the proleptic Gregorian calendar by eras of 400 years.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let mp = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    CivilDateTime {
        date: CivilDate {
            year: year as i32,
            month: month as u8,
            day: day as u8,
        },
        hour: (second_of_day / 3_600) as u8,
        minute: (second_of_day % 3_600 / 60) as u8,
        second: (second_of_day % 60) as u8,
    }
}

/// The workspace's clock: the system time, read each time it is asked.
///
/// `REGOLITH_FAKE_UNIX` pins it to one Unix second for a deterministic capture or test run
/// (`scripts/x11_capture.py` sets it, so the dated-note scenarios name the same day every run).
/// It is a test seam, not a user setting; unset, the clock reads the system time as before.
pub struct SystemClock;

/// The pinned instant, if `value` is a Unix second count.
fn fixed_now(value: Option<&str>) -> Option<CivilDateTime> {
    Some(civil_from_unix(fake_unix_secs(value)?))
}

/// The pinned Unix second count, if `value` is one.
fn fake_unix_secs(value: Option<&str>) -> Option<i64> {
    value?.trim().parse().ok()
}

/// The local UTC offset (seconds east of UTC) right now, from `jiff` — the same local
/// zone [`SystemClock`] reads its civil time from.
pub fn local_utc_offset_secs() -> i32 {
    jiff::Zoned::now().offset().seconds()
}

/// The blocks query clock for the instant `now_secs` (seconds since the Unix epoch): the
/// local date at the local UTC offset, so a query's "today" turns over at local midnight
/// like the daily-note clock, not at UTC midnight. The week start is the `week_start`
/// setting (Md 9a, Monday unless configured).
///
/// `REGOLITH_FAKE_UNIX` keeps its seam: when it pins an instant, that instant at offset
/// zero is the clock (the same UTC reading [`SystemClock`] returns for a pinned instant),
/// so fake instants produce the same deterministic "today" in tests and captures as
/// before. The caller-supplied `now_secs` is then ignored, exactly as the pinned
/// [`SystemClock`] ignores the system time.
pub fn query_clock(now_secs: i64) -> QueryClock {
    query_clock_with_offset(
        now_secs,
        std::env::var("REGOLITH_FAKE_UNIX").ok().as_deref(),
        local_utc_offset_secs(),
        crate::themepref::week_start(),
    )
}

fn query_clock_with_offset(
    now_secs: i64,
    fake: Option<&str>,
    offset_secs: i32,
    week_start: Weekday,
) -> QueryClock {
    if let Some(secs) = fake_unix_secs(fake) {
        return QueryClock::from_unix(secs, 0, week_start);
    }
    QueryClock::from_unix(now_secs, offset_secs, week_start)
}

impl Clock for SystemClock {
    fn now(&self) -> CivilDateTime {
        if let Some(fixed) = fixed_now(std::env::var("REGOLITH_FAKE_UNIX").ok().as_deref()) {
            return fixed;
        }
        let local = jiff::Zoned::now().datetime();
        CivilDateTime {
            date: CivilDate {
                year: i32::from(local.year()),
                month: local.month() as u8,
                day: local.day() as u8,
            },
            hour: local.hour() as u8,
            minute: local.minute() as u8,
            second: local.second() as u8,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> (i32, u8, u8, u8, u8, u8) {
        let c = civil_from_unix(seconds);
        (
            c.date.year,
            c.date.month,
            c.date.day,
            c.hour,
            c.minute,
            c.second,
        )
    }

    #[test]
    fn known_instants_convert_to_their_calendar_dates() {
        assert_eq!(at(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(at(-1), (1969, 12, 31, 23, 59, 59));
        assert_eq!(at(951_782_400), (2000, 2, 29, 0, 0, 0)); // a leap day in a year divisible by 400
        assert_eq!(at(1_700_000_000), (2023, 11, 14, 22, 13, 20));
        assert_eq!(at(1_709_164_800), (2024, 2, 29, 0, 0, 0));
        assert_eq!(at(1_709_251_200), (2024, 3, 1, 0, 0, 0));
    }

    #[test]
    fn the_century_rule_for_leap_years_holds() {
        // 2100 is not a leap year: 2100-02-28 is followed by 2100-03-01. 4107542400 = 2100-03-01 00:00:00 UTC.
        assert_eq!(at(4_107_542_400), (2100, 3, 1, 0, 0, 0));
        assert_eq!(at(4_107_542_400 - 86_400), (2100, 2, 28, 0, 0, 0));
    }

    #[test]
    fn a_pinned_instant_overrides_the_system_clock() {
        let fixed = fixed_now(Some("1796385600")).expect("a valid second count");
        assert_eq!(
            (fixed.date.year, fixed.date.month, fixed.date.day),
            (2026, 12, 4)
        );
        assert_eq!((fixed.hour, fixed.minute, fixed.second), (12, 0, 0));
        assert_eq!(fixed_now(Some(" not a number ")), None);
        assert_eq!(fixed_now(None), None);
    }

    #[test]
    fn the_query_clock_uses_the_local_offset_apart_from_a_pinned_instant() {
        // 2026-01-01T01:00:00Z: at offset -2h the local date is still 2025-12-31; at +2h it
        // is 2026-01-01. The passed week start is carried through either way (Md 9a).
        let instant = 1_767_229_200;
        let west = query_clock_with_offset(instant, None, -2 * 3600, Weekday::Monday);
        assert_eq!(
            (west.today.year, west.today.month, west.today.day),
            (2025, 12, 31)
        );
        assert_eq!(west.utc_offset_secs, -2 * 3600);
        assert_eq!(west.week_start, Weekday::Monday);
        let east = query_clock_with_offset(instant, None, 2 * 3600, Weekday::Monday);
        assert_eq!(
            (east.today.year, east.today.month, east.today.day),
            (2026, 1, 1)
        );
        // A pinned instant wins over both the supplied instant and the offset (offset 0,
        // the same UTC reading SystemClock gives a pinned instant).
        let pinned =
            query_clock_with_offset(instant, Some("1796385600"), 2 * 3600, Weekday::Monday);
        assert_eq!(pinned.now_secs, 1_796_385_600);
        assert_eq!(pinned.utc_offset_secs, 0);
        assert_eq!(
            (pinned.today.year, pinned.today.month, pinned.today.day),
            (2026, 12, 4)
        );
        assert_eq!(pinned.week_start, Weekday::Monday);
        // A configured week start (Md 9a) reaches the query clock unchanged, pinned or not.
        let sunday = query_clock_with_offset(instant, None, 0, Weekday::Sunday);
        assert_eq!(sunday.week_start, Weekday::Sunday);
    }

    #[test]
    fn the_system_clock_gives_a_plausible_date() {
        let now = SystemClock.now();
        assert!(
            now.date.year >= 2024
                && (1..=12).contains(&now.date.month)
                && (1..=31).contains(&now.date.day)
        );
        assert!(now.hour < 24 && now.minute < 60 && now.second < 60);
    }
}
