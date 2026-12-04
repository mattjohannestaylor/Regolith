//! The window's clock for the workspace (REQ-DAILY-2: "today" is asked for each time and never cached). Pure
//! conversion plus a system-time reader, so the conversion is tested without a window.
//!
//! [`SystemClock`] reads the local time with `jiff`, the crate the log already uses (REQ-DAILY-2: the local day, so
//! midnight rollover and time zone changes behave). [`civil_from_unix`] is the pure UTC conversion, kept for tests.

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
    Some(civil_from_unix(value?.trim().parse().ok()?))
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
