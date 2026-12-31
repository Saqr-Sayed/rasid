//! Small Arabic/English parser that turns timeline search text into filters
//! and a local-time range for SQLite.

use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{Datelike, Duration, Local, TimeZone, Weekday};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchQuery {
    pub text: String,
    pub app: Option<String>,
    pub site: Option<String>,
    pub category: Option<String>,
    pub from: Option<i64>,
    pub to: Option<i64>,
}

fn local_midnight(date: chrono::NaiveDate) -> i64 {
    Local
        .from_local_datetime(&date.and_hms_opt(0, 0, 0).unwrap())
        .earliest()
        .map(|dt| dt.timestamp())
        .unwrap_or(0)
}

fn local_time(date: chrono::NaiveDate, hour: u32, minute: u32) -> i64 {
    Local
        .from_local_datetime(&date.and_hms_opt(hour, minute, 0).unwrap())
        .earliest()
        .map(|dt| dt.timestamp())
        .unwrap_or_else(|| local_midnight(date) + (hour as i64) * 3600 + (minute as i64) * 60)
}

fn weekday_from_saturday(date: chrono::NaiveDate) -> i64 {
    match date.weekday() {
        Weekday::Sat => 0,
        Weekday::Sun => 1,
        Weekday::Mon => 2,
        Weekday::Tue => 3,
        Weekday::Wed => 4,
        Weekday::Thu => 5,
        Weekday::Fri => 6,
    }
}

fn phrase_at(haystack: &str, needle: &str) -> Option<(usize, usize)> {
    haystack.match_indices(needle).find_map(|(start, _)| {
        let end = start + needle.len();
        let before_ok = haystack[..start]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric());
        let after_ok = haystack[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric());
        (before_ok && after_ok).then_some((start, end))
    })
}

pub fn parse(query: &str) -> SearchQuery {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    parse_at(query, now)
}

/// Parse search text relative to `now` (Unix seconds), using local time for
/// day/week boundaries.
pub fn parse_at(query: &str, now: i64) -> SearchQuery {
    let mut out = SearchQuery::default();
    let now_dt = Local
        .timestamp_opt(now, 0)
        .single()
        .unwrap_or_else(|| Local.timestamp_opt(0, 0).unwrap());
    let today = now_dt.date_naive();
    let yesterday = today - Duration::days(1);
    let today_mid = local_midnight(today);
    let yesterday_mid = local_midnight(yesterday);
    let day_start = weekday_from_saturday(today);
    let week_start_date = today - Duration::days(day_start);
    let week_start = local_midnight(week_start_date);
    let prev_week_start = local_midnight(week_start_date - Duration::days(7));
    let last_night_from = local_time(yesterday, 18, 0);
    let last_night_to = local_time(today, 6, 0);

    let mut lower = query.to_lowercase();
    let phrases: &[(&str, i64, i64)] = &[
        (
            "بعد منتصف الليل",
            today_mid,
            now,
        ),
        (
            "الليلة الماضية",
            last_night_from,
            last_night_to,
        ),
        (
            "last night",
            last_night_from,
            last_night_to,
        ),
        (
            "last week",
            prev_week_start,
            week_start - 1,
        ),
        (
            "الأسبوع الماضي",
            prev_week_start,
            week_start - 1,
        ),
        (
            "this week",
            week_start,
            now,
        ),
        (
            "الأسبوع الحالي",
            week_start,
            now,
        ),
        ("yesterday", yesterday_mid, today_mid - 1),
        ("أمس", yesterday_mid, today_mid - 1),
        ("today", today_mid, now),
        ("اليوم", today_mid, now),
    ];
    for (phrase, from, to) in phrases {
        if let Some((start, end)) = phrase_at(&lower, phrase) {
            out.from = Some(*from);
            out.to = Some(*to);
            lower.replace_range(start..end, " ");
            break;
        }
    }

    let mut words = Vec::new();
    for token in lower.split_whitespace() {
        let trimmed = token.trim_matches(|c: char| matches!(c, '"' | '\'' | '،' | ',' | '؟' | '?'));
        if let Some((prefix, value)) = trimmed.split_once(':') {
            let value = value.trim().trim_matches('"').to_string();
            if value.is_empty() {
                continue;
            }
            match prefix {
                "app" | "تطبيق" => {
                    out.app = Some(value);
                    continue;
                }
                "site" | "موقع" => {
                    out.site = Some(value);
                    continue;
                }
                "cat" | "category" | "فئة" => {
                    out.category = Some(value);
                    continue;
                }
                _ => {}
            }
        }
        if !trimmed.is_empty() {
            words.push(trimmed);
        }
    }
    out.text = words.join(" ");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
        Local.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap().timestamp()
    }

    #[test]
    fn english_last_night_and_last_week_ranges() {
        // Monday 2026-10-12 12:00 local.
        let now = ts(2026, 10, 12, 12, 0);
        let q = parse_at("youtube last night", now);
        assert_eq!(q.text, "youtube");
        assert_eq!(q.from, Some(ts(2026, 10, 11, 18, 0)));
        assert_eq!(q.to, Some(ts(2026, 10, 12, 6, 0)));

        let week = parse_at("last week rust", now);
        assert_eq!(week.text, "rust");
        assert_eq!(week.from, Some(ts(2026, 10, 3, 0, 0)));
        assert_eq!(week.to, Some(ts(2026, 10, 9, 23, 59) + 59));
    }

    #[test]
    fn arabic_after_midnight_and_filters() {
        let now = ts(2026, 10, 12, 12, 0);
        let q = parse_at("بعد منتصف الليل app:firefox cat:productivity", now);
        assert_eq!(q.from, Some(ts(2026, 10, 12, 0, 0)));
        assert_eq!(q.to, Some(now));
        assert_eq!(q.app.as_deref(), Some("firefox"));
        assert_eq!(q.category.as_deref(), Some("productivity"));
        let arabic = parse_at("موقع:youtube.com فئة:media", now);
        assert_eq!(arabic.site.as_deref(), Some("youtube.com"));
        assert_eq!(arabic.category.as_deref(), Some("media"));
    }

    #[test]
    fn phrases_respect_word_boundaries() {
        let now = ts(2026, 10, 12, 12, 0);
        assert_eq!(parse_at("todays", now).text, "todays");
        assert!(parse_at("todays", now).from.is_none());
        assert_eq!(parse_at("اليومية", now).text, "اليومية");
        assert!(parse_at("اليومية", now).from.is_none());
        assert_eq!(parse_at("أمسك", now).text, "أمسك");
        assert!(parse_at("أمسك", now).from.is_none());
        assert_eq!(parse_at("last weekly", now).text, "last weekly");
        assert!(parse_at("last weekly", now).from.is_none());
        let q = parse_at("today dashboard", now);
        assert_eq!(q.from, Some(ts(2026, 10, 12, 0, 0)));
        assert_eq!(q.text, "dashboard");
    }

    #[test]
    fn night_and_week_ranges_follow_local_clock_across_dst() {
        let now = ts(2026, 3, 8, 12, 0);
        let night = parse_at("last night", now);
        assert_eq!(night.from, Some(ts(2026, 3, 7, 18, 0)));
        assert_eq!(night.to, Some(ts(2026, 3, 8, 6, 0)));
        let week = parse_at("last week", ts(2026, 3, 16, 12, 0));
        assert_eq!(week.from, Some(ts(2026, 3, 7, 0, 0)));
        assert_eq!(week.to, Some(ts(2026, 3, 13, 23, 59) + 59));
    }

    #[test]
    fn plain_text_is_preserved_without_filters() {
        let q = parse_at("راصد dashboard", 0);
        assert_eq!(q.text, "راصد dashboard");
        assert!(q.app.is_none() && q.site.is_none() && q.category.is_none());
        assert!(q.from.is_none() && q.to.is_none());
    }
}
