//! English locale data for version 1 (D58): US, UK and Canadian English. Hand-made from CLDR's English
//! patterns `[A]`; a second language brings a data library (ICU4X) and the right-to-left work with it.

/// Plural categories English uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluralCategory {
    /// Exactly one.
    One,
    /// Everything else, zero included.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    Us,
    Gb,
    Ca,
}

/// One English variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Locale {
    /// `en-US`, `en-GB` or `en-CA`.
    pub id: &'static str,
    style: Style,
    /// The first day of the week, 0 for Sunday to 6 for Saturday.
    pub first_weekday: u8,
    /// Whether the clock is 12-hour.
    pub hour12: bool,
}

/// US English.
pub const EN_US: Locale = Locale {
    id: "en-US",
    style: Style::Us,
    first_weekday: 0,
    hour12: true,
};
/// UK English.
pub const EN_GB: Locale = Locale {
    id: "en-GB",
    style: Style::Gb,
    first_weekday: 1,
    hour12: false,
};
/// Canadian English.
pub const EN_CA: Locale = Locale {
    id: "en-CA",
    style: Style::Ca,
    first_weekday: 0,
    hour12: true,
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
const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// The locale for a tag such as `en-GB`, `en_gb` or `EN-ca`; plain `en` is US English `[A]`. Any other language
/// is `None`: version 1 ships English only.
pub fn locale(tag: &str) -> Option<Locale> {
    match tag.trim().replace('_', "-").to_ascii_lowercase().as_str() {
        "en" | "en-us" => Some(EN_US),
        "en-gb" | "en-uk" => Some(EN_GB),
        "en-ca" => Some(EN_CA),
        _ => None,
    }
}

impl Locale {
    /// The month name, 1 for January; `None` outside 1 to 12.
    pub fn month_name(&self, month: u8) -> Option<&'static str> {
        MONTHS.get(usize::from(month).checked_sub(1)?).copied()
    }

    /// The weekday name, 0 for Sunday; `None` outside 0 to 6.
    pub fn weekday_name(&self, weekday: u8) -> Option<&'static str> {
        WEEKDAYS.get(usize::from(weekday)).copied()
    }

    /// The numeric date: `10/25/2026` (US), `25/10/2026` (UK), `2026-10-25` (Canada).
    pub fn short_date(&self, year: i32, month: u8, day: u8) -> String {
        match self.style {
            Style::Us => format!("{month:02}/{day:02}/{year:04}"),
            Style::Gb => format!("{day:02}/{month:02}/{year:04}"),
            Style::Ca => format!("{year:04}-{month:02}-{day:02}"),
        }
    }

    /// The date in words: `October 25, 2026` (US and Canada), `25 October 2026` (UK).
    pub fn long_date(&self, year: i32, month: u8, day: u8) -> String {
        let name = self.month_name(month).unwrap_or("?");
        match self.style {
            Style::Gb => format!("{day} {name} {year}"),
            Style::Us | Style::Ca => format!("{name} {day}, {year}"),
        }
    }

    /// The time of day: `3:05 PM` (US), `3:05 p.m.` (Canada), `15:05` (UK).
    pub fn time(&self, hour: u8, minute: u8) -> String {
        match self.style {
            Style::Gb => format!("{hour:02}:{minute:02}"),
            Style::Us | Style::Ca => {
                let h12 = match hour % 12 {
                    0 => 12,
                    h => h,
                };
                let (am, pm) = if self.style == Style::Ca {
                    ("a.m.", "p.m.")
                } else {
                    ("AM", "PM")
                };
                format!("{h12}:{minute:02} {}", if hour < 12 { am } else { pm })
            }
        }
    }

    /// A whole number with thousands separators: `1,234,567`.
    pub fn number(&self, value: i64) -> String {
        let grouped = group_digits(&value.unsigned_abs().to_string());
        if value < 0 {
            format!("-{grouped}")
        } else {
            grouped
        }
    }

    /// A number with a fixed count of decimals: `1,234.57`.
    pub fn decimal(&self, value: f64, decimals: usize) -> String {
        if !value.is_finite() {
            return value.to_string();
        }
        let text = format!("{:.*}", decimals, value.abs());
        let (whole, fraction) = match text.split_once('.') {
            Some((w, f)) => (w.to_string(), Some(f.to_string())),
            None => (text, None),
        };
        // Group the digits as written: parsing into an i64 silently turned every whole part of
        // 2^63 or more (and every non-finite value) into 0.
        let grouped = group_digits(&whole);
        let sign = if value < 0.0 && text_has_nonzero(&grouped, fraction.as_deref()) {
            "-"
        } else {
            ""
        };
        match fraction {
            Some(f) => format!("{sign}{grouped}.{f}"),
            None => format!("{sign}{grouped}"),
        }
    }

    /// The plural category of a count: one for 1, other for everything else.
    pub fn plural(&self, count: u64) -> PluralCategory {
        if count == 1 {
            PluralCategory::One
        } else {
            PluralCategory::Other
        }
    }
}

/// Digits with a comma between thousands: `1234567` becomes `1,234,567`.
fn group_digits(digits: &str) -> String {
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn text_has_nonzero(whole: &str, fraction: Option<&str>) -> bool {
    whole.chars().any(|c| c.is_ascii_digit() && c != '0')
        || fraction.is_some_and(|f| f.chars().any(|c| c != '0'))
}
