//! Daily-limit evaluation: per-limit time windows, 80% warnings, snoozes,
//! and consecutive-day limit streaks.

use std::collections::HashMap;

use chrono::Duration;

use super::dates;
use super::format::event_duration;

/// Notification re-alert interval: 10 minutes.
pub const NOTIFY_THROTTLE_MS: i64 = 10 * 60 * 1000;
/// Warning threshold: notify once usage reaches 80% of the limit.
pub const WARNING_RATIO: f64 = 0.8;

/// Minimal daily-log shape for limit math.
#[derive(Debug, Clone)]
pub struct DayLog {
    pub app_name: String,
    pub category: String,
    pub site: String,
    pub event_type: String,
    pub start_time: i64,
    pub duration: Option<i64>,
}

/// A limit plus its optional daily schedule window and snooze timestamp.
#[derive(Debug, Clone, PartialEq)]
pub struct LimitRule {
    pub target: String,
    pub kind: String,
    pub minutes: i64,
    /// Minutes from local midnight (0..=1440). `end <= start` wraps overnight.
    pub start_minute: i64,
    pub end_minute: i64,
    /// Bit `d` (0=Saturday .. 6=Friday) enables that weekday.
    pub days_mask: i64,
    pub snooze_until: i64,
}

impl LimitRule {
    pub fn new(target: &str, kind: &str, minutes: i64) -> Self {
        LimitRule {
            target: target.to_string(),
            kind: kind.to_string(),
            minutes,
            start_minute: 0,
            end_minute: 1440,
            days_mask: 127,
            snooze_until: 0,
        }
    }

    pub fn from_tuple(t: (String, String, i64)) -> Self {
        Self::new(&t.0, &t.1, t.2)
    }

    pub fn from_schedule(t: (String, String, i64, i64, i64, i64, i64)) -> Self {
        LimitRule {
            target: t.0,
            kind: t.1,
            minutes: t.2,
            start_minute: t.3.clamp(0, 1440),
            end_minute: t.4.clamp(0, 1440),
            days_mask: t.5.clamp(0, 127),
            snooze_until: t.6.max(0),
        }
    }

    pub fn key(&self) -> String {
        format!("{}:{}", self.kind, normalize_target(&self.kind, &self.target))
    }

    pub fn applies_dow(&self, dow: u32) -> bool {
        (0..7).contains(&dow) && self.days_mask & (1i64 << dow) != 0
    }

    pub fn is_snoozed(&self, now_sec: i64) -> bool {
        self.snooze_until > now_sec
    }
}

pub fn normalize_target(kind: &str, target: &str) -> String {
    if kind == "site" { target.to_lowercase() } else { target.to_string() }
}

fn schedule_window(rule: &LimitRule) -> (i64, i64) {
    let sm = rule.start_minute.clamp(0, 1440);
    let em = rule.end_minute.clamp(0, 1440);
    if em > sm {
        (sm, em)
    } else if em < sm {
        (sm, em + 1440)
    } else {
        (0, 0)
    }
}

fn log_matches(rule: &LimitRule, l: &DayLog) -> bool {
    if l.event_type == "system" {
        return false;
    }
    match rule.kind.as_str() {
        "app" => l.app_name == rule.target,
        "site" => !l.site.is_empty() && l.site.eq_ignore_ascii_case(&rule.target),
        _ => (if l.category.is_empty() { "other" } else { &l.category }) == rule.target,
    }
}

/// Seconds of `[start, end)` that fall inside the rule's schedule windows.
fn overlap_with_schedule(start: i64, end: i64, rule: &LimitRule) -> i64 {
    if end <= start {
        return 0;
    }
    let (sm, em) = schedule_window(rule);
    let mut day = dates::date_of(start) - Duration::days(1);
    let last = dates::date_of(end);
    let mut total = 0i64;
    while day <= last {
        if rule.applies_dow(dates::dow_of_date(day)) {
            let ws = dates::local_minutes(day, sm);
            let we = dates::local_minutes(day, em);
            total += (end.min(we) - start.max(ws)).max(0);
        }
        day += Duration::days(1);
    }
    total
}

fn rule_used_secs(logs: &[DayLog], rule: &LimitRule, now_sec: i64) -> i64 {
    logs.iter()
        .filter(|l| log_matches(rule, l))
        .map(|l| {
            let d = event_duration(l.start_time, l.duration, now_sec).max(0);
            overlap_with_schedule(l.start_time, l.start_time + d, rule)
        })
        .sum()
}

fn rule_used_on_day(logs: &[DayLog], rule: &LimitRule, day_mid: i64, now_sec: i64) -> i64 {
    let day_end = dates::add_days(day_mid, 1);
    logs.iter()
        .filter(|l| log_matches(rule, l))
        .map(|l| {
            let d = event_duration(l.start_time, l.duration, now_sec).max(0);
            let s = l.start_time.max(day_mid);
            let e = (l.start_time + d).min(day_end);
            overlap_with_schedule(s, e, rule)
        })
        .sum()
}

/// Exceeded limits: `kind:target` → minutes used.
pub fn evaluate_limits(logs: &[DayLog], limits: &[LimitRule], now_sec: i64) -> HashMap<String, f64> {
    let mut over = HashMap::new();
    for rule in limits {
        if rule.minutes <= 0 {
            continue;
        }
        let used = rule_used_secs(logs, rule, now_sec) as f64 / 60.0;
        if used > rule.minutes as f64 {
            over.insert(rule.key(), used);
        }
    }
    over
}

/// Limits at 80–100% usage (not yet exceeded): `kind:target` → minutes used.
pub fn limit_warnings(logs: &[DayLog], limits: &[LimitRule], now_sec: i64) -> HashMap<String, f64> {
    let mut warnings = HashMap::new();
    for rule in limits {
        if rule.minutes <= 0 {
            continue;
        }
        let used = rule_used_secs(logs, rule, now_sec) as f64 / 60.0;
        let max = rule.minutes as f64;
        if used >= max * WARNING_RATIO && used < max {
            warnings.insert(rule.key(), used);
        }
    }
    warnings
}

/// Whether a limit alert may re-fire: strictly more than 10 minutes
/// since the last notification for that key.
pub fn should_notify(last_ms: i64, now_ms: i64) -> bool {
    now_ms - last_ms > NOTIFY_THROTTLE_MS
}

fn schedule_segments(start: i64, end: i64, rule: &LimitRule) -> Vec<(i64, i64)> {
    if end <= start {
        return Vec::new();
    }
    let (sm, em) = schedule_window(rule);
    let mut day = dates::date_of(start) - Duration::days(1);
    let last = dates::date_of(end);
    let mut out = Vec::new();
    while day <= last {
        if rule.applies_dow(dates::dow_of_date(day)) {
            let ws = dates::local_minutes(day, sm);
            let we = dates::local_minutes(day, em);
            let s = start.max(ws);
            let e = end.min(we);
            if e > s {
                out.push((s, e));
            }
        }
        day += Duration::days(1);
    }
    out
}

fn merge_intervals(mut spans: Vec<(i64, i64)>) -> Vec<(i64, i64)> {
    spans.sort_unstable();
    let mut merged: Vec<(i64, i64)> = Vec::new();
    for (start, end) in spans {
        if let Some(last) = merged.last_mut() {
            if start <= last.1 {
                last.1 = last.1.max(end);
                continue;
            }
        }
        merged.push((start, end));
    }
    merged
}

fn rule_usage_spans(logs: &[DayLog], rule: &LimitRule, now_sec: i64) -> Vec<(i64, i64)> {
    let mut spans = Vec::new();
    for l in logs.iter().filter(|l| log_matches(rule, l)) {
        let d = event_duration(l.start_time, l.duration, now_sec).max(0);
        spans.extend(schedule_segments(l.start_time, l.start_time + d, rule));
    }
    merge_intervals(spans)
}

/// Total seconds over today's limits, capped at the day's total.
/// Overlapping rules share the union of their overage spans instead of double counting.
pub fn day_overage(logs: &[DayLog], limits: &[LimitRule], now_sec: i64) -> i64 {
    let day_total: i64 = logs
        .iter()
        .filter(|l| l.event_type != "system")
        .map(|l| event_duration(l.start_time, l.duration, now_sec).max(0))
        .sum();
    let mut overage_spans = Vec::new();
    for rule in limits {
        if rule.minutes <= 0 {
            continue;
        }
        let used = rule_used_secs(logs, rule, now_sec);
        if used <= rule.minutes * 60 {
            continue;
        }
        let mut remaining = rule.minutes * 60;
        for (start, end) in rule_usage_spans(logs, rule, now_sec) {
            let len = end - start;
            if remaining >= len {
                remaining -= len;
            } else {
                let over_start = start + remaining;
                remaining = 0;
                if end > over_start {
                    overage_spans.push((over_start, end));
                }
            }
        }
    }
    let over: i64 = merge_intervals(overage_spans).iter().map(|(s, e)| e - s).sum();
    over.min(day_total)
}

/// Parse a time-of-day field (`9:30`, `09:30`, `17`, `0930`) into minutes.
/// Accepts Arabic-Indic and Persian digits; `24:00` equals 1440.
pub fn parse_time_minute(input: &str) -> Option<i64> {
    let normalized: String = input
        .trim()
        .chars()
        .filter_map(|c| match c {
            '٠'..='٩' => Some(char::from_u32('0' as u32 + (c as u32 - '٠' as u32)).unwrap()),
            '۰'..='۹' => Some(char::from_u32('0' as u32 + (c as u32 - '۰' as u32)).unwrap()),
            c => Some(c),
        })
        .collect();
    let normalized = normalized.trim();
    if normalized.is_empty() {
        return None;
    }
    let (h, m) = if let Some((hs, ms)) = normalized.split_once(':') {
        if hs.is_empty() || ms.is_empty() || !hs.chars().all(|c| c.is_ascii_digit()) || !ms.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let h: i64 = hs.parse().ok()?;
        let m: i64 = ms.parse().ok()?;
        if ms.len() != 2 && ms != "0" {
            return None;
        }
        (h, m)
    } else if !normalized.chars().all(|c| c.is_ascii_digit()) {
        return None;
    } else if normalized.len() <= 2 {
        (normalized.parse().ok()?, 0)
    } else if normalized.len() <= 4 {
        let padded = format!("{:0>4}", normalized);
        (padded[..2].parse().ok()?, padded[2..].parse().ok()?)
    } else {
        return None;
    };
    let minute = h * 60 + m;
    if h > 24 || m > 59 || minute > 1440 || (h == 24 && m != 0) {
        None
    } else {
        Some(minute)
    }
}

pub fn format_time_minute(minute: i64) -> String {
    let m = minute.clamp(0, 1440);
    format!("{:02}:{:02}", m / 60, m % 60)
}

#[derive(Debug, Clone, PartialEq)]
pub struct LimitStreak {
    pub kind: String,
    pub target: String,
    pub minutes: i64,
    pub streak: u32,
}

/// Consecutive days (ending today, capped at the two-week Insights fetch window)
/// where the limit was used and stayed within its daily allowance on scheduled days.
pub fn limit_streaks(
    logs: &[DayLog],
    rules: &[LimitRule],
    week_start: i64,
    now_sec: i64,
) -> Vec<LimitStreak> {
    let today = dates::start_of_day(now_sec);
    let earliest = dates::add_days(week_start, -7);
    let mut out = Vec::new();
    for rule in rules {
        if rule.minutes <= 0 {
            continue;
        }
        let mut streak = 0u32;
        let mut day = today;
        while day >= earliest {
            if !rule.applies_dow(dates::dow(day)) {
                day = dates::add_days(day, -1);
                continue;
            }
            let used = rule_used_on_day(logs, rule, day, now_sec);
            if used == 0 {
                // Zero-use days do not count and today is still in progress.
                day = dates::add_days(day, -1);
                continue;
            }
            if used <= rule.minutes * 60 {
                streak += 1;
                day = dates::add_days(day, -1);
            } else {
                break;
            }
        }
        out.push(LimitStreak {
            kind: rule.kind.clone(),
            target: rule.target.clone(),
            minutes: rule.minutes,
            streak,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(app: &str, cat: &str, secs: i64) -> DayLog {
        DayLog {
            app_name: app.into(),
            category: cat.into(),
            site: String::new(),
            event_type: "app".into(),
            start_time: 1000,
            duration: Some(secs),
        }
    }

    fn rule(target: &str, kind: &str, minutes: i64) -> LimitRule {
        LimitRule::new(target, kind, minutes)
    }

    fn ts(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
        use chrono::{Local, TimeZone};
        Local.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap().timestamp()
    }

    #[test]
    fn exceeded_app_limit_detected() {
        let logs = vec![log("firefox", "تصفح", 7200)];
        let limits = vec![rule("firefox", "app", 60)];
        let over = evaluate_limits(&logs, &limits, 5000);
        assert!(over.contains_key("app:firefox"));
    }

    #[test]
    fn under_limit_not_flagged() {
        let logs = vec![log("firefox", "تصفح", 600)];
        let limits = vec![rule("firefox", "app", 60)];
        let over = evaluate_limits(&logs, &limits, 5000);
        assert!(!over.contains_key("app:firefox"));
    }

    #[test]
    fn system_events_ignored() {
        let mut l = log("firefox", "تصفح", 7200);
        l.event_type = "system".into();
        let limits = vec![rule("firefox", "app", 60)];
        let over = evaluate_limits(&[l], &limits, 5000);
        assert!(over.is_empty());
    }

    #[test]
    fn throttle_ten_minutes() {
        assert!(should_notify(0, 11 * 60 * 1000));
        assert!(!should_notify(0, 5 * 60 * 1000));
        assert!(!should_notify(1000, 1000 + 10 * 60 * 1000));
        assert!(should_notify(1000, 1000 + 10 * 60 * 1000 + 1));
    }

    #[test]
    fn site_limit_and_overage_match_case_insensitively() {
        let mut l = log("firefox", "تصفح", 7200);
        l.site = "YouTube.com".into();
        let limits = vec![rule("youtube.com", "site", 60)];
        let over = evaluate_limits(&[l.clone()], &limits, 5000);
        assert!(over.contains_key("site:youtube.com"));
        assert_eq!(day_overage(&[l], &limits, 5000), 3600);
    }

    #[test]
    fn category_limit_detected() {
        let logs = vec![log("firefox", "تصفح", 7200)];
        let limits = vec![rule("تصفح", "category", 60)];
        let over = evaluate_limits(&logs, &limits, 5000);
        assert!(over.contains_key("category:تصفح"));
    }

    #[test]
    fn overage_capped_by_day_total() {
        let logs = vec![log("firefox", "تصفح", 7200)];
        let limits = vec![rule("firefox", "app", 60)];
        assert_eq!(day_overage(&logs, &limits, 5000), 3600);
    }

    #[test]
    fn warnings_cover_eighty_to_hundred_percent_only() {
        let limits = vec![rule("firefox", "app", 50)];
        let at = |mins: i64| {
            let mut l = log("firefox", "تصفح", mins * 60);
            l.start_time = ts(2026, 10, 10, 10, 0);
            l
        };
        assert!(limit_warnings(&[at(39)], &limits, ts(2026, 10, 10, 12, 0)).is_empty());
        assert!(limit_warnings(&[at(40)], &limits, ts(2026, 10, 10, 12, 0)).contains_key("app:firefox"));
        assert!(limit_warnings(&[at(49)], &limits, ts(2026, 10, 10, 12, 0)).contains_key("app:firefox"));
        assert!(limit_warnings(&[at(50)], &limits, ts(2026, 10, 10, 12, 0)).is_empty(),
            "exactly at the limit is not an approaching warning");
        let over = [at(51)];
        assert!(limit_warnings(&over, &limits, ts(2026, 10, 10, 12, 0)).is_empty());
        assert!(evaluate_limits(&over, &limits, ts(2026, 10, 10, 12, 0)).contains_key("app:firefox"));
    }

    #[test]
    fn schedule_window_and_weekday_mask_filter_usage() {
        let now = ts(2026, 10, 10, 18, 0); // Saturday
        let mut limits = vec![rule("firefox", "app", 60)];
        limits[0].start_minute = 9 * 60;
        limits[0].end_minute = 17 * 60;
        limits[0].days_mask = 1; // Saturday only (dow 0)
        // Runs 08:00–11:00: only 09:00–11:00 counts = 120m > 60m.
        let mut inside = log("firefox", "تصفح", 3 * 3600);
        inside.start_time = ts(2026, 10, 10, 8, 0);
        assert!(evaluate_limits(&[inside], &limits, now).contains_key("app:firefox"));
        // Entirely outside the window.
        let mut outside = log("firefox", "تصفح", 3600);
        outside.start_time = ts(2026, 10, 10, 18, 0);
        assert!(evaluate_limits(&[outside], &limits, now).is_empty());
        // Sunday (dow 1) is not enabled in the mask.
        let mut sunday = log("firefox", "تصفح", 2 * 3600);
        sunday.start_time = ts(2026, 10, 11, 10, 0);
        assert!(evaluate_limits(&[sunday], &limits, ts(2026, 10, 11, 18, 0)).is_empty());
    }

    #[test]
    fn overnight_schedule_counts_after_midnight() {
        let mut limits = vec![rule("firefox", "app", 60)];
        limits[0].start_minute = 22 * 60;
        limits[0].end_minute = 6 * 60;
        limits[0].days_mask = 1; // Saturday 22:00 → Sunday 06:00
        let mut late = log("firefox", "تصفح", 2 * 3600);
        late.start_time = ts(2026, 10, 11, 0, 30); // Sunday 00:30
        let now = ts(2026, 10, 11, 3, 0);
        assert!(evaluate_limits(&[late], &limits, now).contains_key("app:firefox"));
        // Friday night is not scheduled because mask has only Saturday.
        let mut friday = log("firefox", "تصفح", 2 * 3600);
        friday.start_time = ts(2026, 10, 10, 0, 30); // Saturday early from Friday night
        assert!(evaluate_limits(&[friday], &limits, now).is_empty());
    }

    #[test]
    fn time_parsing_handles_formats_and_arabic_digits() {
        assert_eq!(parse_time_minute("9:30"), Some(570));
        assert_eq!(parse_time_minute("09:05"), Some(545));
        assert_eq!(parse_time_minute("17"), Some(1020));
        assert_eq!(parse_time_minute("0930"), Some(570));
        assert_eq!(parse_time_minute("24:00"), Some(1440));
        assert_eq!(parse_time_minute("٢٢:٣٠"), Some(1350));
        assert_eq!(parse_time_minute("25:00"), None);
        assert_eq!(parse_time_minute("12:60"), None);
        assert_eq!(parse_time_minute("abc"), None);
    }

    #[test]
    fn overage_unions_overlapping_rules() {
        let mut l = log("firefox", "تصفح", 7200);
        l.start_time = ts(2026, 10, 10, 10, 0);
        let now = ts(2026, 10, 10, 12, 0);
        let limits = vec![rule("firefox", "app", 60), rule("تصفح", "category", 60)];
        assert_eq!(day_overage(&[l], &limits, now), 3600, "overlapping rules share overage hour");
    }

    #[test]
    fn streaks_treat_zero_usage_as_pending_not_break() {
        let week_start = ts(2026, 10, 10, 0, 0);
        let now = ts(2026, 10, 12, 15, 0);
        let limits = vec![rule("firefox", "app", 60)];
        let mut yesterday = log("firefox", "تصفح", 30 * 60);
        yesterday.start_time = ts(2026, 10, 11, 10, 0);
        let streaks = limit_streaks(&[yesterday.clone()], &limits, week_start, now);
        assert_eq!(streaks[0].streak, 1, "today still in progress");
        let mut today = log("firefox", "تصفح", 10 * 60);
        today.start_time = ts(2026, 10, 12, 10, 0);
        let streaks = limit_streaks(&[today.clone(), yesterday], &limits, week_start, now);
        assert_eq!(streaks[0].streak, 2);
    }

    #[test]
    fn zero_length_schedule_is_inactive() {
        let mut rule = rule("firefox", "app", 60);
        rule.start_minute = 10 * 60;
        rule.end_minute = 10 * 60;
        let now = ts(2026, 10, 10, 12, 0);
        let mut l = log("firefox", "تصفح", 3 * 3600);
        l.start_time = ts(2026, 10, 10, 8, 0);
        assert!(evaluate_limits(&[l.clone()], &[rule.clone()], now).is_empty());
        assert!(limit_warnings(&[l], &[rule], now).is_empty());
    }

    #[test]
    fn streaks_count_consecutive_days_within_limit() {
        let week_start = ts(2026, 10, 10, 0, 0); // Saturday
        let now = ts(2026, 10, 12, 15, 0); // Monday
        let limits = vec![rule("firefox", "app", 60)];
        let mut logs = Vec::new();
        for day in [10, 11, 12] {
            let mut l = log("firefox", "تصفح", 30 * 60);
            l.start_time = ts(2026, 10, day, 10, 0);
            logs.push(l);
        }
        let streaks = limit_streaks(&logs, &limits, week_start, now);
        assert_eq!(streaks[0].streak, 3);
        let mut over = log("firefox", "تصفح", 90 * 60);
        over.start_time = ts(2026, 10, 11, 10, 0);
        logs.push(over);
        let streaks = limit_streaks(&logs, &limits, week_start, now);
        assert_eq!(streaks[0].streak, 1, "yesterday broke the streak; only today counts");
    }
}
