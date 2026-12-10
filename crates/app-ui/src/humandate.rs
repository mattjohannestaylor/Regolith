//! Dates as people read them (D260, SURF-2): `4 Dec 2026, 21:44` and `2 hours ago`, for History and Trash rows,
//! which used to show raw Unix seconds.

use jiff::{Timestamp, tz::TimeZone};

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `unix` seconds as `4 Dec 2026, 21:44` in `zone`. A value that is not a valid instant is shown as it is.
pub fn human_date(unix: i64, zone: &TimeZone) -> String {
    match Timestamp::from_second(unix) {
        Ok(ts) => {
            let dt = ts.to_zoned(zone.clone()).datetime();
            format!(
                "{} {} {}, {:02}:{:02}",
                dt.day(),
                MONTHS[(dt.month() - 1) as usize],
                dt.year(),
                dt.hour(),
                dt.minute()
            )
        }
        Err(_) => unix.to_string(),
    }
}

/// [`human_date`] in the system's time zone.
pub fn human_date_local(unix: i64) -> String {
    human_date(unix, &TimeZone::system())
}

/// The local time of day, `21:44`, for a History row under its day header (D268 §8.1).
pub fn time_local(unix: i64) -> String {
    time_in(unix, &TimeZone::system())
}

fn time_in(unix: i64, zone: &TimeZone) -> String {
    match Timestamp::from_second(unix) {
        Ok(ts) => {
            let dt = ts.to_zoned(zone.clone()).datetime();
            format!("{:02}:{:02}", dt.hour(), dt.minute())
        }
        Err(_) => unix.to_string(),
    }
}

/// The local calendar day as a grouping key, `2026-12-04` (D268 §8.1). Two instants with the same
/// key share a day header.
pub fn day_key_local(unix: i64) -> String {
    day_key_in(unix, &TimeZone::system())
}

fn day_key_in(unix: i64, zone: &TimeZone) -> String {
    match Timestamp::from_second(unix) {
        Ok(ts) => {
            let dt = ts.to_zoned(zone.clone()).datetime();
            format!("{:04}-{:02}-{:02}", dt.year(), dt.month(), dt.day())
        }
        Err(_) => unix.to_string(),
    }
}

/// The local calendar day as a header label, `4 Dec 2026` (D268 §8.1).
pub fn day_label_local(unix: i64) -> String {
    day_label_in(unix, &TimeZone::system())
}

fn day_label_in(unix: i64, zone: &TimeZone) -> String {
    match Timestamp::from_second(unix) {
        Ok(ts) => {
            let dt = ts.to_zoned(zone.clone()).datetime();
            format!(
                "{} {} {}",
                dt.day(),
                MONTHS[(dt.month() - 1) as usize],
                dt.year()
            )
        }
        Err(_) => unix.to_string(),
    }
}

/// How long before `now` the instant `then` was, in the largest whole unit: `just now`, `5 minutes ago`,
/// `1 hour ago`, `3 days ago`. A time in the future reads `just now`.
pub fn relative(now: i64, then: i64) -> String {
    let secs = now.saturating_sub(then);
    let plural = |n: i64, unit: &str| {
        if n == 1 {
            format!("1 {unit} ago")
        } else {
            format!("{n} {unit}s ago")
        }
    };
    match secs {
        s if s < 60 => "just now".to_string(),
        s if s < 3_600 => plural(s / 60, "minute"),
        s if s < 86_400 => plural(s / 3_600, "hour"),
        s if s < 30 * 86_400 => plural(s / 86_400, "day"),
        s if s < 365 * 86_400 => plural(s / (30 * 86_400), "month"),
        s => plural(s / (365 * 86_400), "year"),
    }
}

/// A byte count as people read it (D260, SURF-13): `288 B`, `1.2 KB`, `3.4 MB` (1 KB = 1024 bytes).
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// What kind of file a name is, for the attachment caption: `SVG image`, `PDF document`, or `XYZ file`.
pub fn file_kind(name: &str) -> String {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "svg" => "SVG image".to_string(),
        "png" => "PNG image".to_string(),
        "jpg" | "jpeg" => "JPEG image".to_string(),
        "webp" => "WebP image".to_string(),
        "jxl" => "JPEG XL image".to_string(),
        "gif" => "GIF image".to_string(),
        "pdf" => "PDF document".to_string(),
        "" => "File".to_string(),
        other => format!("{} file", other.to_ascii_uppercase()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn d260_dates_read_as_day_month_year_and_time() {
        // 2026-12-04 21:44:00 UTC.
        assert_eq!(
            human_date(1_796_420_640, &TimeZone::UTC),
            "4 Dec 2026, 21:44"
        );
        assert_eq!(human_date(i64::MAX, &TimeZone::UTC), i64::MAX.to_string());
    }

    #[test]
    fn d260_sizes_and_kinds_read_as_words() {
        assert_eq!(human_size(288), "288 B");
        assert_eq!(human_size(1_229), "1.2 KB");
        assert_eq!(human_size(3_565_158), "3.4 MB");
        assert_eq!(file_kind("diagram.svg"), "SVG image");
        assert_eq!(file_kind("a.tar.ZST"), "ZST file");
        assert_eq!(file_kind("noext"), "File");
    }

    #[test]
    fn d260_relative_times_use_the_largest_whole_unit() {
        let now = 1_000_000_000;
        assert_eq!(relative(now, now - 5), "just now");
        assert_eq!(relative(now, now - 60), "1 minute ago");
        assert_eq!(relative(now, now - 7_200), "2 hours ago");
        assert_eq!(relative(now, now - 3 * 86_400), "3 days ago");
        assert_eq!(relative(now, now - 400 * 86_400), "1 year ago");
        assert_eq!(relative(now, now + 50), "just now");
    }

    /// D268 §8.1: the history groups rows by local day, and each row shows only the time of day.
    #[test]
    fn d268_history_day_headers_and_times() {
        // 2026-12-04 21:44:00 UTC and 2026-12-05 00:10:00 UTC.
        assert_eq!(time_in(1_796_420_640, &TimeZone::UTC), "21:44");
        assert_eq!(day_key_in(1_796_420_640, &TimeZone::UTC), "2026-12-04");
        assert_eq!(day_key_in(1_796_429_400, &TimeZone::UTC), "2026-12-05");
        assert_eq!(day_label_in(1_796_420_640, &TimeZone::UTC), "4 Dec 2026");
        // Two instants on the same local day share a key, however far apart in hours.
        assert_eq!(
            day_key_in(1_796_420_640, &TimeZone::UTC),
            day_key_in(1_796_420_640 + 3_600, &TimeZone::UTC)
        );
    }
}
