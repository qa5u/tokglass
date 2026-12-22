//! Time helpers. Every row stores a local hour and a local ISO day, because that
//! is what a person means by "today".

use chrono::{Datelike, Local, TimeZone, Utc};

pub fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

pub fn local_day(ts_ms: i64) -> String {
    match Local.timestamp_millis_opt(ts_ms).single() {
        Some(dt) => format!("{:04}-{:02}-{:02}", dt.year(), dt.month(), dt.day()),
        None => "1970-01-01".into(),
    }
}

pub fn local_hour(ts_ms: i64) -> i64 {
    match Local.timestamp_millis_opt(ts_ms).single() {
        Some(dt) => chrono::Timelike::hour(&dt) as i64,
        None => 0,
    }
}

pub fn today() -> String {
    local_day(now_ms())
}

/// Shift an ISO day by `days`.
pub fn add_days(day: &str, days: i64) -> String {
    let base = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d");
    match base {
        Ok(d) => (d + chrono::Duration::days(days))
            .format("%Y-%m-%d")
            .to_string(),
        Err(_) => day.to_string(),
    }
}

/// Monday-based start of the week containing `day`.
pub fn week_start(day: &str) -> String {
    let Ok(d) = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d") else {
        return day.to_string();
    };
    let offset = d.weekday().num_days_from_monday() as i64;
    (d - chrono::Duration::days(offset)).format("%Y-%m-%d").to_string()
}

pub fn month_start(day: &str) -> String {
    match chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d") {
        Ok(d) => format!("{:04}-{:02}-01", d.year(), d.month()),
        Err(_) => day.to_string(),
    }
}

/// Last day of the month containing `day`.
pub fn month_end(day: &str) -> String {
    let start = month_start(day);
    let next = add_days(&start, 32);
    add_days(&month_start(&next), -1)
}

/// "2026-12" -> "December 2026", for the calendar header.
pub fn month_label(month: &str) -> String {
    match chrono::NaiveDate::parse_from_str(&format!("{month}-01"), "%Y-%m-%d") {
        Ok(d) => d.format("%B %Y").to_string(),
        Err(_) => month.to_string(),
    }
}

pub fn year_start(day: &str) -> String {
    match chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d") {
        Ok(d) => format!("{:04}-01-01", d.year()),
        Err(_) => day.to_string(),
    }
}

pub fn days_between(from: &str, to: &str) -> i64 {
    let a = chrono::NaiveDate::parse_from_str(from, "%Y-%m-%d");
    let b = chrono::NaiveDate::parse_from_str(to, "%Y-%m-%d");
    match (a, b) {
        (Ok(a), Ok(b)) => (b - a).num_days() + 1,
        _ => 0,
    }
}

/// Windows FILETIME-style ticks, matching what the original tracker stored so an
/// existing `files` table stays valid and nothing is re-read needlessly.
pub fn ticks_from_system_time(t: std::time::SystemTime) -> i64 {
    let dur = t.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    (dur.as_millis() as i64) * 10_000 + 621_355_968_000_000_000
}

#[cfg(test)]
pub fn temp_path(tag: &str, ext: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "tg-{tag}-{}-{}-{n}.{ext}",
        std::process::id(),
        now_ms()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_arithmetic_crosses_month_and_year() {
        assert_eq!(add_days("2026-01-01", -1), "2025-12-31");
        assert_eq!(add_days("2026-02-28", 1), "2026-03-01");
        assert_eq!(add_days("2024-02-28", 1), "2024-02-29", "leap year");
        assert_eq!(add_days("2026-12-31", 1), "2027-01-01");
    }

    #[test]
    fn presets_land_on_the_right_boundaries() {
        // 2026-12-22 is a Tuesday, so the week starts Monday the 21st.
        assert_eq!(week_start("2026-12-22"), "2026-12-21");
        assert_eq!(week_start("2026-12-21"), "2026-12-21", "a Monday is its own week start");
        assert_eq!(week_start("2026-12-27"), "2026-12-21", "Sunday belongs to the week before");
        assert_eq!(month_start("2026-12-22"), "2026-12-01");
        assert_eq!(year_start("2026-12-22"), "2026-01-01");
        assert_eq!(month_start("2026-03-31"), "2026-03-01");
        assert_eq!(month_end("2026-12-22"), "2026-12-31");
        assert_eq!(month_end("2026-02-10"), "2026-02-28");
        assert_eq!(month_end("2024-02-10"), "2024-02-29", "leap year");
        assert_eq!(month_end("2026-04-01"), "2026-04-30");
        assert_eq!(month_label("2026-12"), "December 2026");
    }

    #[test]
    fn day_spans_are_inclusive() {
        assert_eq!(days_between("2026-12-22", "2026-12-22"), 1, "today is one day");
        assert_eq!(days_between("2026-12-16", "2026-12-22"), 7);
        assert_eq!(days_between("2026-01-01", "2026-12-31"), 365);
        assert_eq!(days_between("bogus", "2026-12-22"), 0);
    }

    #[test]
    fn local_day_and_hour_are_consistent() {
        let ts = now_ms();
        let day = local_day(ts);
        assert_eq!(day.len(), 10);
        assert_eq!(&day[4..5], "-");
        assert_eq!(&day[7..8], "-");
        let hour = local_hour(ts);
        assert!((0..24).contains(&hour));
        assert_eq!(local_day(0), "1970-01-01");
        // A day string never leaks an hour or a timezone suffix.
        assert!(!day.contains('T'));
        assert!(!day.contains(':'));
    }

    #[test]
    fn ticks_match_the_dotnet_epoch() {
        // The original tracker stored FILETIME ticks: unix 0 is 621355968000000000.
        let t = std::time::UNIX_EPOCH;
        assert_eq!(ticks_from_system_time(t), 621_355_968_000_000_000);
        let later = t + std::time::Duration::from_millis(1000);
        // one millisecond is ten thousand ticks
        assert_eq!(ticks_from_system_time(later), 621_355_968_000_000_000 + 10_000_000);
    }
}
