//! Scheduled daily/weekly summary schedule and localized notification copy.

use chrono::{DateTime, Datelike, Duration, Local, TimeZone, Timelike, Weekday};

use crate::db::Db;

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

fn local_midnight(date: chrono::NaiveDate) -> Option<i64> {
    let naive = date.and_hms_opt(0, 0, 0)?;
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|d| d.timestamp())
}

fn weekly_target_friday(now: chrono::DateTime<Local>) -> Option<chrono::NaiveDate> {
    let date = now.date_naive();
    match now.weekday() {
        Weekday::Fri if now.hour() >= 21 => Some(date),
        Weekday::Sat => Some(date - Duration::days(1)),
        Weekday::Sun => Some(date - Duration::days(2)),
        _ => None,
    }
}

/// Due when the local clock has reached 21:00 and nothing was sent for that day/week.
/// Weekly summaries fire on Friday evening and catch up on Saturday/Sunday.
pub fn schedule_due(
    frequency: &str,
    now: chrono::DateTime<Local>,
    last_sent: &str,
) -> Option<SummaryPeriod> {
    match frequency.trim() {
        "daily" => {
            if now.hour() < 21 {
                return None;
            }
            let today = now.format("%Y-%m-%d").to_string();
            (last_sent != today).then_some(SummaryPeriod::Daily)
        }
        "weekly" => {
            let target = weekly_target_friday(now)?;
            let key = target.format("%Y-%m-%d").to_string();
            (last_sent != key).then_some(SummaryPeriod::Weekly)
        }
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
    let from = local_midnight(start).unwrap_or_else(|| now.timestamp());
    (from, now.timestamp())
}

fn due_summary_range(period: SummaryPeriod, now: chrono::DateTime<Local>) -> (i64, i64) {
    let (from, to) = summary_range(period, now);
    if period == SummaryPeriod::Weekly {
        if let Some(target) = weekly_target_friday(now) {
            if target < now.date_naive() {
                let week_start = target - Duration::days(6);
                return (
                    local_midnight(week_start).unwrap_or(from),
                    local_midnight(target + Duration::days(1))
                        .map(|midnight| midnight - 1)
                        .unwrap_or(to),
                );
            }
        }
    }
    (from, to)
}

fn duration(arabic: bool, secs: i64) -> String {
    if secs <= 0 {
        return "—".to_string();
    }
    let m = secs / 60;
    let s = secs % 60;
    if m >= 60 {
        let (h, rem) = (m / 60, m % 60);
        if arabic {
            if rem > 0 { format!("{h}س {rem}د") } else { format!("{h}س") }
        } else if rem > 0 {
            format!("{h}h {rem}m")
        } else {
            format!("{h}h")
        }
    } else if m == 0 {
        if arabic {
            if s > 0 { format!("{s}ث") } else { "0د".to_string() }
        } else if s > 0 {
            format!("{s}s")
        } else {
            "0s".to_string()
        }
    } else if arabic {
        if s > 0 { format!("{m}د {s}ث") } else { format!("{m}د") }
    } else if s > 0 {
        format!("{m}m {s}s")
    } else {
        format!("{m}m")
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

pub fn resolved_lang(db: &Db) -> &'static str {
    match db.get_setting("lang").as_deref().map(str::trim) {
        Some("ar") => "ar",
        Some("en") => "en",
        _ => {
            let locale = std::env::var("LC_ALL")
                .or_else(|_| std::env::var("LC_MESSAGES"))
                .or_else(|_| std::env::var("LANG"))
                .unwrap_or_default()
                .to_ascii_lowercase();
            if locale.starts_with("en") { "en" } else { "ar" }
        }
    }
}

fn last_sent_for(db: &Db, period: SummaryPeriod) -> String {
    let key = match period {
        SummaryPeriod::Daily => "summary_last_sent_daily",
        SummaryPeriod::Weekly => "summary_last_sent_weekly",
    };
    db.get_setting(key)
        .filter(|value| !value.is_empty())
        .or_else(|| db.get_setting("summary_last_sent"))
        .unwrap_or_default()
}

/// Check whether a summary is due without marking it sent.
/// Callers must call [`mark_summary_sent`] after the notification succeeds.
pub fn check_summary(
    db: &Db,
    now: DateTime<Local>,
    lang: &str,
) -> Option<(SummaryPeriod, String, String)> {
    let frequency = db.get_setting("summary_frequency").unwrap_or_default();
    let period = match frequency.trim() {
        "daily" => schedule_due("daily", now, &last_sent_for(db, SummaryPeriod::Daily)),
        "weekly" => schedule_due("weekly", now, &last_sent_for(db, SummaryPeriod::Weekly)),
        _ => None,
    }?;
    let (from, to) = due_summary_range(period, now);
    let now_ts = now.timestamp();
    let data = SummaryData {
        period,
        total_secs: db.activity_total_at(from, to, now_ts),
        top_app: db.get_report_at(from, to, "app", now_ts).into_iter().next().map(|(name, _)| name),
        top_category: db.get_report_at(from, to, "category", now_ts).into_iter().next().map(|(name, _)| name),
    };
    let (title, body) = format_summary(&data, lang);
    Some((period, title, body))
}

/// Record that a due summary was delivered so it is not sent again.
pub fn mark_summary_sent(db: &Db, now: DateTime<Local>, period: SummaryPeriod) {
    let (key, value) = match period {
        SummaryPeriod::Daily => (
            "summary_last_sent_daily",
            now.format("%Y-%m-%d").to_string(),
        ),
        SummaryPeriod::Weekly => (
            "summary_last_sent_weekly",
            weekly_target_friday(now)
                .unwrap_or_else(|| now.date_naive())
                .format("%Y-%m-%d")
                .to_string(),
        ),
    };
    db.set_setting(key, &value);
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
        // Catch up on Saturday/Sunday when the app was closed on Friday evening.
        assert_eq!(schedule_due("weekly", dt(2026, 12, 26, 10, 0), ""), Some(SummaryPeriod::Weekly));
        assert_eq!(schedule_due("weekly", dt(2026, 12, 26, 10, 0), "2026-12-25"), None);
        assert_eq!(schedule_due("weekly", dt(2026, 12, 27, 10, 0), "2026-12-25"), None);
        assert_eq!(schedule_due("weekly", dt(2026, 12, 28, 21, 0), ""), None);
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

    fn temp_db_path() -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "rasid-summary-test-{}-{}.db",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn resolved_lang_prefers_saved_setting() {
        let path = temp_db_path();
        let db = Db::open(&path);
        db.set_setting("lang", "en");
        assert_eq!(resolved_lang(&db), "en");
        db.set_setting("lang", "ar");
        assert_eq!(resolved_lang(&db), "ar");
        drop(db);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn short_durations_omit_zero_minutes() {
        let data = SummaryData {
            period: SummaryPeriod::Daily,
            total_secs: 30,
            top_app: None,
            top_category: None,
        };
        let (_, en) = format_summary(&data, "en");
        assert!(en.starts_with("Today: 30s ·"), "{en}");
        let (_, ar) = format_summary(&data, "ar");
        assert!(ar.starts_with("اليوم: 30ث ·"), "{ar}");
        let zero = SummaryData { total_secs: 0, ..data };
        assert!(format_summary(&zero, "en").1.contains("Today: —"));
    }

    #[test]
    fn check_summary_fires_only_after_marking_and_uses_period_keys() {
        let path = temp_db_path();
        let db = Db::open(&path);
        db.set_setting("summary_frequency", "daily");
        let now = dt(2026, 12, 28, 21, 0);
        let (period, title, body) = check_summary(&db, now, "en").expect("summary due");
        assert_eq!(period, SummaryPeriod::Daily);
        assert_eq!(title, "Rasid daily summary");
        assert!(body.contains("Top app: —"), "{body}");
        assert!(db.get_setting("summary_last_sent_daily").is_none(),
            "checking must not record delivery before notification succeeds");
        assert!(check_summary(&db, now, "en").is_some(), "still due until marked");
        mark_summary_sent(&db, now, period);
        assert_eq!(
            db.get_setting("summary_last_sent_daily").as_deref(),
            Some("2026-12-28")
        );
        assert!(check_summary(&db, now, "en").is_none());
        drop(db);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn weekly_summary_catches_up_on_saturday_for_friday_week() {
        let path = temp_db_path();
        let db = Db::open(&path);
        db.set_setting("summary_frequency", "weekly");
        let saturday = dt(2026, 12, 26, 10, 0);
        let (period, title, _) = check_summary(&db, saturday, "en").expect("weekly due");
        assert_eq!(period, SummaryPeriod::Weekly);
        assert_eq!(title, "Rasid weekly summary");
        mark_summary_sent(&db, saturday, period);
        assert_eq!(
            db.get_setting("summary_last_sent_weekly").as_deref(),
            Some("2026-12-25"),
            "keyed by the completed Friday"
        );
        assert!(check_summary(&db, saturday, "en").is_none());
        assert!(check_summary(&db, dt(2026, 12, 27, 10, 0), "en").is_none());
        drop(db);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn summary_copy_is_localized_with_western_digits() {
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
        assert!(ar_body.contains("اليوم: 2س 15د"), "{ar_body}");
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
