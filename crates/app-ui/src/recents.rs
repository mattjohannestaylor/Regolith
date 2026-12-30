//! How the recent-vault list is shown (D251): the last-opened label and a path shortened in the
//! middle. Pure, so the window and the tests share it without a window.

use std::path::Path;

use regolith_markdown_vault_core::CivilDateTime;

/// The last-opened label of a recent vault: `Today 14:32`, `Yesterday 09:05`, otherwise the date
/// `2026-11-28`. `now` is the same clock the workspace stamps entries with.
pub fn opened_label(last: CivilDateTime, now: CivilDateTime) -> String {
    let day = |t: &CivilDateTime| {
        jiff::civil::date(t.date.year as i16, t.date.month as i8, t.date.day as i8)
    };
    let time = format!("{:02}:{:02}", last.hour, last.minute);
    let (last_day, today) = (day(&last), day(&now));
    if last_day == today {
        format!("Today {time}")
    } else if today.yesterday().is_ok_and(|y| y == last_day) {
        format!("Yesterday {time}")
    } else {
        format!(
            "{:04}-{:02}-{:02}",
            last.date.year, last.date.month, last.date.day
        )
    }
}

/// `path` shortened to at most `max` characters by replacing middle components with `…`. The first
/// and last components are always kept, so the drive or home and the vault's own name stay visible.
pub fn middle_ellipsis(path: &Path, max: usize) -> String {
    let full = path.display().to_string();
    if full.chars().count() <= max {
        return full;
    }
    let sep = std::path::MAIN_SEPARATOR;
    let parts: Vec<&str> = full.split(sep).collect();
    if parts.len() <= 2 {
        return full;
    }
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    // Keep as many trailing components as fit after `first/…/`.
    let mut tail: Vec<&str> = vec![last];
    for part in parts[1..parts.len() - 1].iter().rev() {
        let candidate = format!(
            "{first}{sep}…{sep}{part}{sep}{}",
            tail.join(&sep.to_string())
        );
        if candidate.chars().count() > max {
            break;
        }
        tail.insert(0, part);
    }
    format!("{first}{sep}…{sep}{}", tail.join(&sep.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use regolith_markdown_vault_core::CivilDate;

    fn at(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> CivilDateTime {
        CivilDateTime {
            date: CivilDate { year, month, day },
            hour,
            minute,
            second: 0,
        }
    }

    #[test]
    fn labels_read_today_yesterday_or_the_date() {
        let now = at(2026, 12, 4, 12, 0);
        assert_eq!(opened_label(at(2026, 12, 4, 14, 32), now), "Today 14:32");
        assert_eq!(opened_label(at(2026, 12, 3, 9, 5), now), "Yesterday 09:05");
        assert_eq!(opened_label(at(2026, 11, 28, 9, 5), now), "2026-11-28");
        assert_eq!(opened_label(at(2025, 12, 4, 9, 5), now), "2025-12-04");
    }

    #[test]
    fn yesterday_crosses_a_month_and_a_year_boundary() {
        assert_eq!(
            opened_label(at(2026, 11, 30, 23, 59), at(2026, 12, 1, 0, 1)),
            "Yesterday 23:59"
        );
        assert_eq!(
            opened_label(at(2025, 12, 31, 8, 0), at(2026, 1, 1, 8, 0)),
            "Yesterday 08:00"
        );
        assert_eq!(
            opened_label(at(2026, 2, 28, 8, 0), at(2026, 3, 2, 8, 0)),
            "2026-02-28"
        );
    }

    #[test]
    fn long_paths_lose_their_middle_not_their_ends() {
        let sep = std::path::MAIN_SEPARATOR;
        let mut p = std::path::PathBuf::from(sep.to_string());
        for part in [
            "home",
            "someone",
            "Documents",
            "very",
            "deep",
            "folder",
            "My Vault",
        ] {
            p.push(part);
        }
        assert_eq!(middle_ellipsis(&p, 80), p.display().to_string());
        let short = middle_ellipsis(&p, 30);
        assert!(short.starts_with(&format!("{sep}…{sep}")), "{short}");
        assert!(short.ends_with(&format!("{sep}My Vault")), "{short}");
        assert!(short.contains('…'), "{short}");
        assert!(short.chars().count() <= 30, "{short}");
    }
}
