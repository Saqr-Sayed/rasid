//! Scheduled daily/weekly summary schedule and localized notification copy.

use chrono::{Datelike, Duration, Local, TimeZone, Timelike, Weekday};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SummaryPeriod {
    Daily,
    Weekly,
}

pub struct SummaryData {
    pub period: SummaryPeriod,
    pub total_secs: i64,
    pub top_app: Option<String>,
    pub top_category: Option<String>,
}

/// Due when the local clock has reached 21:00 and nothing was sent for that day.
pub fn schedule_due(
    frequency: &str,
    now: chrono::DateTime<Local>,
    last_sent: &str,
) -> Option<SummaryPeriod> {
    if now.hour() < 21 {
        return None;
    }
    let today = now.format("%Y-%m-%d").to_string();
    if last_sent == today {
        return None;
    }
    match frequency.trim() {
        "daily" => Some(SummaryPeriod::Daily),
        "weekly" if now.weekday() == Weekday::Fri => Some(SummaryPeriod::Weekly),
        _ => None,
    }
}

/// Local range `[from, to]` for today or the current Saturday-first week.
pub fn summary_range(period: SummaryPeriod, now: chrono::DateTime<Local>) -> (i64, i64) {
    let date = now.date_naive();
    let start = match period {
        SummaryPeriod::Daily => date,
        SummaryPeriod::Weekly => {
            let days_from_sat = (date.weekday().num_days_from_monday() as i64 + 2) % 7;
            date - Duration::days(days_from_sat)
        }
    };
    let naive = start.and_hms_opt(0, 0, 0).unwrap();
    let from = Local
        .from_local_datetime(&naive)
        .single()
        .map(|d| d.timestamp())
        .unwrap_or(now.timestamp());
    (from, now.timestamp())
}

fn digits(arabic: bool, value: &str) -> String {
    if !arabic {
        return value.to_string();
    }
    value
        .chars()
        .map(|c| match c {
            '0'..='9' => char::from_u32('٠' as u32 + (c as u32 - '0' as u32)).unwrap(),
            other => other,
        })
        .collect()
}

fn duration(arabic: bool, secs: i64) -> String {
    if secs <= 0 {
        return "—".to_string();
    }
    let m = secs / 60;
    let s = secs % 60;
    if m >= 60 {
        if arabic {
            format!("{}س {}د", digits(true, &(m / 60).to_string()), digits(true, &(m % 60).to_string()))
        } else {
            format!("{}h {}m", m / 60, m % 60)
        }
    } else if arabic {
        format!("{}د {}ث", digits(true, &m.to_string()), digits(true, &s.to_string()))
    } else {
        format!("{m}m {s}s")
    }
}

fn category_label(arabic: bool, raw: &str) -> String {
    let value = match raw.trim() {
        "media" | "وسائط" => if arabic { "وسائط" } else { "Media" },
        "reading" | "قراءة" => if arabic { "قراءة" } else { "Reading" },
        "games" | "ألعاب" => if arabic { "ألعاب" } else { "Games" },
        "entertainment" | "ترفيه" => if arabic { "ترفيه" } else { "Entertainment" },
        "productivity" | "إنتاجية" => if arabic { "إنتاجية" } else { "Productivity" },
        "browsing" | "تصفح" => if arabic { "تصفح" } else { "Browsing" },
        "social-media" | "سوشيال ميديا" => if arabic { "سوشيال ميديا" } else { "Social media" },
        "listening" | "استماع" => if arabic { "استماع" } else { "Listening" },
        "other" | "أخرى" => if arabic { "أخرى" } else { "Other" },
        other => other,
    };
    value.to_string()
}

/// Returns (title, body) localized for the summary notification.
pub fn format_summary(data: &SummaryData, lang: &str) -> (String, String) {
    let arabic = lang != "en";
    let weekly = matches!(data.period, SummaryPeriod::Weekly);
    let title = match (arabic, weekly) {
        (true, false) => "ملخص راصد اليومي",
        (true, true) => "ملخص راصد الأسبوعي",
        (false, false) => "Rasid daily summary",
        (false, true) => "Rasid weekly summary",
    };
    let when = match (arabic, weekly) {
        (true, false) => "اليوم",
        (true, true) => "هذا الأسبوع",
        (false, false) => "Today",
        (false, true) => "This week",
    };
    let top_app_label = if arabic { "أكثر تطبيق" } else { "Top app" };
    let top_cat_label = if arabic { "أكثر فئة" } else { "Top category" };
    let app = data.top_app.clone().unwrap_or_else(|| "—".to_string());
    let category = data
        .top_category
        .as_deref()
        .map(|c| category_label(arabic, c))
        .unwrap_or_else(|| "—".to_string());
    let body = format!(
        "{when}: {} · {top_app_label}: {app} · {top_cat_label}: {category}",
        duration(arabic, data.total_secs)
    );
    (title.to_string(), body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Local, TimeZone};

    fn dt(y: i32, m: u32, d: u32, h: u32, mi: u32) -> chrono::DateTime<Local> {
        Local.with_ymd_and_hms(y, m, d, h, mi, 0).unwrap()
    }

    #[test]
    fn daily_and_weekly_schedules_fire_once_after_21_local() {
        let before = dt(2026, 12, 28, 20, 59);
        assert_eq!(schedule_due("daily", before, ""), None);
        let due = dt(2026, 12, 28, 21, 0);
        assert_eq!(schedule_due("daily", due, ""), Some(SummaryPeriod::Daily));
        assert_eq!(schedule_due("daily", due, "2026-12-28"), None);
        assert_eq!(schedule_due("daily", dt(2026, 12, 29, 21, 0), "2026-12-28"), Some(SummaryPeriod::Daily));
        assert_eq!(schedule_due("off", due, ""), None);

        // Friday 2026-12-25 is the last day of the Saturday-first week.
        assert_eq!(schedule_due("weekly", dt(2026, 12, 25, 20, 0), ""), None);
        assert_eq!(schedule_due("weekly", dt(2026, 12, 24, 21, 0), ""), None);
        assert_eq!(schedule_due("weekly", dt(2026, 12, 25, 21, 0), ""), Some(SummaryPeriod::Weekly));
        assert_eq!(schedule_due("weekly", dt(2026, 12, 25, 21, 5), "2026-12-25"), None);
    }

    #[test]
    fn summary_ranges_start_at_local_day_or_saturday_midnight() {
        let now = dt(2026, 12, 28, 21, 0); // Monday
        let (d_from, d_to) = summary_range(SummaryPeriod::Daily, now);
        assert_eq!(d_from, dt(2026, 12, 28, 0, 0).timestamp());
        assert_eq!(d_to, now.timestamp());
        let (w_from, w_to) = summary_range(SummaryPeriod::Weekly, now);
        assert_eq!(w_from, dt(2026, 12, 26, 0, 0).timestamp());
        assert_eq!(w_to, now.timestamp());
    }

    #[test]
    fn summary_copy_is_localized_with_arabic_digits() {
        let data = SummaryData {
            period: SummaryPeriod::Daily,
            total_secs: 8100,
            top_app: Some("Firefox".into()),
            top_category: Some("productivity".into()),
        };
        let (en_title, en_body) = format_summary(&data, "en");
        assert_eq!(en_title, "Rasid daily summary");
        assert!(en_body.contains("Today: 2h 15m"));
        assert!(en_body.contains("Top app: Firefox"));
        assert!(en_body.contains("Top category: Productivity"));

        let (ar_title, ar_body) = format_summary(&data, "ar");
        assert_eq!(ar_title, "ملخص راصد اليومي");
        assert!(ar_body.contains("اليوم: ٢س ١٥د"), "{ar_body}");
        assert!(ar_body.contains("أكثر تطبيق: Firefox"));
        assert!(ar_body.contains("أكثر فئة: إنتاجية"));
        let weekly = SummaryData {
            period: SummaryPeriod::Weekly,
            total_secs: 90,
            top_app: None,
            top_category: None,
        };
        let (en_title, en_body) = format_summary(&weekly, "en");
        assert_eq!(en_title, "Rasid weekly summary");
        assert!(en_body.contains("This week: 1m 30s"));
        assert!(en_body.contains("Top app: —"));
    }
}
