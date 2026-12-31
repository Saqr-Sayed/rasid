//! Date helpers ported verbatim from `rasid-ui/src/lib/dates.ts`.
//!
//! Saturday-first week (0=Saturday .. 6=Friday), local timezone.

use chrono::{Datelike, Local, NaiveDate, TimeZone};

/// Local-midnight Unix timestamp for a calendar date.
pub(crate) fn midnight_ts(date: NaiveDate) -> i64 {
    let naive = date.and_hms_opt(0, 0, 0).expect("midnight is always valid");
    naive
        .and_local_timezone(Local)
        .earliest()
        .map(|dt| dt.timestamp())
        .unwrap_or(0)
}

/// Calendar date (local) of a Unix timestamp.
pub(crate) fn date_of(ts: i64) -> NaiveDate {
    Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|dt| dt.date_naive())
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(1970, 1, 1).unwrap())
}

/// Day of week: 0=Saturday .. 6=Friday (local time).
/// Port of `dow`: `(getDay() + 1) % 7`.
pub fn dow(ts: i64) -> u32 {
    dow_of_date(date_of(ts))
}

pub(crate) fn dow_of_date(date: NaiveDate) -> u32 {
    (date.weekday().num_days_from_sunday() + 1) % 7
}

/// Start of the day containing `ts` (local midnight, Unix seconds).
pub fn start_of_day(ts: i64) -> i64 {
    midnight_ts(date_of(ts))
}

/// Elapsed days in the current locale week starting at `first_dow` (1..=7).
pub fn elapsed_week_days_for(now: i64, first_dow: u32) -> i64 {
    let first = first_dow % 7;
    ((((dow(now) + 7 - first) % 7) + 1) as i64).clamp(1, 7)
}

/// Elapsed days in the current Saturday→Friday week (1..=7).
pub fn elapsed_week_days(now: i64) -> i64 {
    elapsed_week_days_for(now, 0)
}

/// Local midnight of the week containing `ts`, starting at `first_dow`.
pub fn week_start_ts(ts: i64, first_dow: u32) -> i64 {
    let date = date_of(ts);
    let first = first_dow % 7;
    let delta = (dow_of_date(date) + 7 - first) % 7;
    midnight_ts(date - chrono::Duration::days(delta as i64))
}

/// Local midnight `days` calendar days after the day containing `ts`.
pub(crate) fn add_days(ts: i64, days: i64) -> i64 {
    midnight_ts(date_of(ts) + chrono::Duration::days(days))
}

/// Local wall-clock timestamp for `minutes` after midnight on `date`.
/// Handles DST offsets and day overflow (e.g. `1440` → next midnight).
pub(crate) fn local_minutes(date: NaiveDate, minutes: i64) -> i64 {
    let day_offset = minutes.div_euclid(1440);
    let minute = minutes.rem_euclid(1440);
    let target = date + chrono::Duration::days(day_offset);
    let naive = target
        .and_hms_opt((minute / 60) as u32, (minute % 60) as u32, 0)
        .expect("minute of day is valid");
    naive
        .and_local_timezone(Local)
        .earliest()
        .map(|dt| dt.timestamp())
        .unwrap_or_else(|| midnight_ts(target) + minute * 60)
}

/// Locale week starting at `first_dow`: `offset=0` is current week, 1 previous, etc.
pub fn days_of_week_for(offset: i64, first_dow: u32) -> Vec<i64> {
    let first = first_dow % 7;
    let today = Local::now().date_naive();
    let delta = (dow_of_date(today) + 7 - first) % 7;
    let start = today - chrono::Duration::days(delta as i64 + offset * 7);
    (0..7)
        .map(|i| midnight_ts(start + chrono::Duration::days(i)))
        .collect()
}

/// Fixed Saturday→Friday week: `offset=0` is the current week, 1 the previous, etc.
/// Returns 7 local-midnight Unix timestamps.
pub fn days_of_week(offset: i64) -> Vec<i64> {
    days_of_week_for(offset, 0)
}

/// Day range in seconds: `[start of day, last second of day]`.
pub fn day_range(ts: i64) -> (i64, i64) {
    let s = start_of_day(ts);
    let e = add_days(s, 1) - 1;
    (s, e)
}

/// Parse a local `YYYY-MM-DD` date into the start or end of that day.
pub fn parse_date_bound(raw: &str, end_of_day: bool) -> Option<i64> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let date = NaiveDate::parse_from_str(raw, "%Y-%m-%d").ok()?;
    let start = midnight_ts(date);
    if end_of_day {
        Some(add_days(start, 1) - 1)
    } else {
        Some(start)
    }
}

/// Month range in seconds: `[first second of month, last second of month]`.
pub fn month_range(ts: i64) -> (i64, i64) {
    let d = date_of(ts);
    let first = NaiveDate::from_ymd_opt(d.year(), d.month(), 1).unwrap();
    let next = if d.month() == 12 {
        NaiveDate::from_ymd_opt(d.year() + 1, 1, 1).unwrap()
    } else {
        NaiveDate::from_ymd_opt(d.year(), d.month() + 1, 1).unwrap()
    };
    (midnight_ts(first), midnight_ts(next) - 1)
}

/// Shift by calendar months, clamping the day to the target month's length.
pub fn shift_month(ts: i64, months: i32) -> i64 {
    let d = date_of(ts);
    let total = d.year() * 12 + d.month0() as i32 + months;
    let year = total.div_euclid(12);
    let month = total.rem_euclid(12) as u32 + 1;
    let last_day = (1..=31)
        .rev()
        .find(|day| NaiveDate::from_ymd_opt(year, month, *day).is_some())
        .unwrap();
    let day = d.day().min(last_day);
    midnight_ts(NaiveDate::from_ymd_opt(year, month, day).unwrap())
}

/// Year range in seconds: `[first second of year, last second of year]`.
pub fn year_range(ts: i64) -> (i64, i64) {
    let d = date_of(ts);
    let first = NaiveDate::from_ymd_opt(d.year(), 1, 1).unwrap();
    let next = NaiveDate::from_ymd_opt(d.year() + 1, 1, 1).unwrap();
    (midnight_ts(first), midnight_ts(next) - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Datelike, Local, TimeZone, Timelike};

    fn ts(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
        Local.with_ymd_and_hms(y, m, d, h, min, 0).unwrap().timestamp()
    }

    #[test]
    fn dow_saturday_is_zero() {
        assert_eq!(dow(ts(2026, 10, 10, 12, 0)), 0);
    }

    #[test]
    fn dow_sunday_is_one_and_friday_is_six() {
        assert_eq!(dow(ts(2026, 10, 11, 12, 0)), 1);
        assert_eq!(dow(ts(2026, 10, 9, 12, 0)), 6);
    }

    #[test]
    fn elapsed_week_days_runs_one_to_seven() {
        assert_eq!(elapsed_week_days(ts(2026, 10, 10, 12, 0)), 1);
        assert_eq!(elapsed_week_days(ts(2026, 10, 12, 12, 0)), 3);
        assert_eq!(elapsed_week_days(ts(2026, 10, 16, 23, 0)), 7);
    }

    #[test]
    fn days_of_week_sat_to_fri() {
        let days = days_of_week(0);
        assert_eq!(days.len(), 7);
        assert_eq!(dow(days[0]), 0);
        assert_eq!(dow(days[6]), 6);
        assert_eq!(days[6] - days[0], 6 * 86400);
    }

    #[test]
    fn day_range_covers_full_day() {
        let (s, e) = day_range(ts(2026, 10, 9, 15, 30));
        assert_eq!(e - s, 86400 - 1);
        let dt = Local.timestamp_opt(s, 0).unwrap();
        assert_eq!((dt.hour(), dt.minute(), dt.second()), (0, 0, 0));
        assert_eq!(dt.day(), 9);
    }

    #[test]
    fn month_range_first_to_last() {
        let (s, e) = month_range(ts(2026, 10, 15, 12, 0));
        let sd = Local.timestamp_opt(s, 0).unwrap();
        let ed = Local.timestamp_opt(e, 0).unwrap();
        assert_eq!((sd.day(), ed.day()), (1, 31));
    }

    #[test]
    fn shift_month_clamps_and_handles_leap_years() {
        let dec = shift_month(ts(2024, 12, 28, 10, 0), -12);
        let dt = Local.timestamp_opt(dec, 0).unwrap();
        assert_eq!((dt.year(), dt.month(), dt.day()), (2023, 12, 28));
        let feb = shift_month(ts(2024, 1, 31, 10, 0), 1);
        let dt = Local.timestamp_opt(feb, 0).unwrap();
        assert_eq!((dt.year(), dt.month(), dt.day()), (2024, 2, 29));
        let next_feb = shift_month(ts(2023, 1, 31, 10, 0), 1);
        let dt = Local.timestamp_opt(next_feb, 0).unwrap();
        assert_eq!((dt.year(), dt.month(), dt.day()), (2023, 2, 28));
    }

    #[test]
    fn year_range_full_year() {
        let (s, e) = year_range(ts(2026, 6, 1, 0, 0));
        let sd = Local.timestamp_opt(s, 0).unwrap();
        let ed = Local.timestamp_opt(e, 0).unwrap();
        assert_eq!((sd.month(), sd.day()), (1, 1));
        assert_eq!((ed.month(), ed.day()), (12, 31));
    }

    #[test]
    fn locale_week_start_and_elapsed_days() {
        let mon = Local.with_ymd_and_hms(2026, 10, 12, 12, 0, 0).unwrap().timestamp();
        let sun = Local.with_ymd_and_hms(2026, 10, 11, 12, 0, 0).unwrap().timestamp();
        let mon_start = Local.with_ymd_and_hms(2026, 10, 12, 0, 0, 0).unwrap().timestamp();
        let oct10 = Local.with_ymd_and_hms(2026, 10, 10, 0, 0, 0).unwrap().timestamp();
        let oct5 = Local.with_ymd_and_hms(2026, 10, 5, 0, 0, 0).unwrap().timestamp();
        assert_eq!(week_start_ts(mon, 0), oct10);
        assert_eq!(week_start_ts(mon, 2), mon_start);
        assert_eq!(week_start_ts(sun, 2), oct5);
        assert_eq!(elapsed_week_days_for(mon, 2), 1);
        assert_eq!(elapsed_week_days_for(sun, 2), 7);
        assert_eq!(elapsed_week_days_for(mon, 0), 3);
    }

    #[test]
    fn parse_date_bound_covers_local_day() {
        let start = parse_date_bound("2026-10-09", false).unwrap();
        let end = parse_date_bound(" 2026-10-09 ", true).unwrap();
        let sd = Local.timestamp_opt(start, 0).unwrap();
        let ed = Local.timestamp_opt(end, 0).unwrap();
        assert_eq!((sd.hour(), sd.minute(), sd.day()), (0, 0, 9));
        assert_eq!((ed.hour(), ed.minute(), ed.day()), (23, 59, 9));
        assert_eq!(end - start, 86400 - 1);
        assert!(parse_date_bound("", false).is_none());
        assert!(parse_date_bound("09/10/2026", false).is_none());
    }
}
