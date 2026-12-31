//! Weekly goals and consecutive-day goal streaks.

use super::dates;
use super::format::event_duration;
use super::insights::InsightLog;
use super::limits::normalize_target;

#[derive(Debug, Clone, PartialEq)]
pub struct Goal {
    pub target: String,
    pub kind: String,
    pub minutes: i64,
    /// `"max"` (stay at or under) or `"min"` (reach at least).
    pub direction: String,
}

impl Goal {
    pub fn from_tuple(t: (String, String, i64, String)) -> Self {
        Goal { target: t.0, kind: t.1, minutes: t.2.max(1), direction: t.3 }
    }

    pub fn key(&self) -> String {
        format!("{}:{}", self.kind, normalize_target(&self.kind, &self.target))
    }

    pub fn is_min(&self) -> bool {
        self.direction == "min"
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GoalProgress {
    pub goal: Goal,
    pub label: String,
    pub used_secs: i64,
    /// 0..=100, clamped for progress bars.
    pub percent: f64,
    pub met: bool,
    pub streak: u32,
}

fn matches(goal: &Goal, l: &InsightLog) -> bool {
    if l.event_type == "system" {
        return false;
    }
    match goal.kind.as_str() {
        "app" => l.app_name == goal.target,
        "site" => !l.site.is_empty() && l.site.eq_ignore_ascii_case(&goal.target),
        _ => (if l.category.is_empty() { "other" } else { &l.category }) == goal.target,
    }
}

fn label_for(goal: &Goal, logs: &[InsightLog]) -> String {
    logs.iter()
        .find(|l| matches(goal, l))
        .map(|l| match goal.kind.as_str() {
            "app" => {
                if l.friendly_name.is_empty() { l.app_name.clone() } else { l.friendly_name.clone() }
            }
            "site" => {
                if l.site_friendly.is_empty() { l.site.clone() } else { l.site_friendly.clone() }
            }
            _ => goal.target.clone(),
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| goal.target.clone())
}

fn usage_between(logs: &[InsightLog], goal: &Goal, from: i64, to: i64, now_sec: i64) -> i64 {
    logs.iter()
        .filter(|l| matches(goal, l))
        .map(|l| {
            let d = event_duration(l.start_time, l.duration, now_sec).max(0);
            let s = l.start_time.max(from);
            let e = (l.start_time + d).min(to);
            (e - s).max(0)
        })
        .sum()
}

/// Evaluate each goal's progress for the selected week and compute its
/// current streak from the two-week Insights log window.
pub fn compute_goal_progress(
    logs: &[InsightLog],
    goals: &[Goal],
    week_start: i64,
    now_sec: i64,
) -> Vec<GoalProgress> {
    let week_end = dates::add_days(week_start, 7);
    let today = dates::start_of_day(now_sec);
    let earliest = dates::add_days(week_start, -7);
    goals
        .iter()
        .map(|goal| {
            let used_secs = usage_between(logs, goal, week_start, week_end, now_sec);
            let target_secs = goal.minutes * 60;
            let met = if goal.is_min() { used_secs >= target_secs } else { used_secs <= target_secs };
            let percent = if target_secs > 0 {
                ((used_secs as f64 / target_secs as f64) * 100.0).clamp(0.0, 100.0)
            } else {
                100.0
            };

            // Streak: daily share of the weekly goal (weekly minutes / 7).
            let daily_target = (target_secs / 7).max(1);
            let mut streak = 0u32;
            let mut day = today;
            while day >= earliest {
                let day_end = dates::add_days(day, 1);
                let used_day = usage_between(logs, goal, day, day_end, now_sec);
                let day_met = if goal.is_min() {
                    used_day >= daily_target
                } else {
                    used_day > 0 && used_day <= daily_target
                };
                if day == today && (goal.is_min() && !day_met || !goal.is_min() && used_day == 0) {
                    // Today is still in progress; don't break a min-goal or unused max-goal streak yet.
                    day = dates::add_days(day, -1);
                    continue;
                }
                if day_met {
                    streak += 1;
                    day = dates::add_days(day, -1);
                } else {
                    break;
                }
            }

            GoalProgress {
                goal: goal.clone(),
                label: label_for(goal, logs),
                used_secs,
                percent,
                met,
                streak,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(app: &str, site: &str, cat: &str, start: i64, dur: i64) -> InsightLog {
        InsightLog {
            app_name: app.into(),
            friendly_name: format!("{app} friendly"),
            site: site.into(),
            site_friendly: format!("{site} friendly"),
            category: cat.into(),
            event_type: "app".into(),
            start_time: start,
            duration: Some(dur),
            detail: String::new(),
        }
    }

    fn ts(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> i64 {
        use chrono::{Local, TimeZone};
        Local.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap().timestamp()
    }

    #[test]
    fn max_goal_met_and_progress_capped() {
        let week_start = ts(2026, 10, 10, 0, 0);
        let now = ts(2026, 10, 12, 12, 0);
        let logs = vec![log("firefox", "", "browsing", ts(2026, 10, 11, 10, 0), 90 * 60)];
        let goals = vec![
            Goal { target: "firefox".into(), kind: "app".into(), minutes: 120, direction: "max".into() },
            Goal { target: "firefox".into(), kind: "app".into(), minutes: 60, direction: "max".into() },
        ];
        let progress = compute_goal_progress(&logs, &goals, week_start, now);
        assert!(progress[0].met);
        assert_eq!(progress[0].percent, 75.0);
        assert_eq!(progress[0].label, "firefox friendly");
        assert!(!progress[1].met);
        assert_eq!(progress[1].percent, 100.0, "bar clamps over 100%");
    }

    #[test]
    fn min_goal_and_incomplete_today_preserves_streak() {
        let week_start = ts(2026, 10, 10, 0, 0);
        let now = ts(2026, 10, 12, 12, 0);
        let logs = vec![
            log("code", "", "productivity", ts(2026, 10, 10, 10, 0), 60 * 60),
            log("code", "", "productivity", ts(2026, 10, 11, 10, 0), 60 * 60),
            log("code", "", "productivity", ts(2026, 10, 12, 10, 0), 10 * 60),
        ];
        // Weekly goal 420 min => daily share 60 min. Today only 10 min so far.
        let goals = vec![Goal { target: "code".into(), kind: "app".into(), minutes: 420, direction: "min".into() }];
        let progress = compute_goal_progress(&logs, &goals, week_start, now);
        assert_eq!(progress[0].streak, 2, "today is still in progress");
        assert!(!progress[0].met);
    }

    #[test]
    fn max_goal_does_not_count_zero_use_days() {
        let week_start = ts(2026, 10, 10, 0, 0);
        let now = ts(2026, 10, 12, 12, 0);
        let goals = vec![Goal { target: "firefox".into(), kind: "app".into(), minutes: 420, direction: "max".into() }];
        assert_eq!(compute_goal_progress(&[], &goals, week_start, now)[0].streak, 0);
        let logs = vec![log("firefox", "", "browsing", ts(2026, 10, 11, 10, 0), 30 * 60)];
        assert_eq!(compute_goal_progress(&logs, &goals, week_start, now)[0].streak, 1);
        let logs = vec![log("firefox", "", "browsing", ts(2026, 10, 12, 10, 0), 90 * 60)];
        assert_eq!(compute_goal_progress(&logs, &goals, week_start + 2 * 86400, now)[0].streak, 0);
    }

    #[test]
    fn site_goal_is_case_insensitive_and_empty_category_is_other() {
        let week_start = ts(2026, 10, 10, 0, 0);
        let now = ts(2026, 10, 10, 18, 0);
        let logs = vec![
            log("firefox", "YouTube.com", "", ts(2026, 10, 10, 10, 0), 30 * 60),
        ];
        let goals = vec![
            Goal { target: "youtube.com".into(), kind: "site".into(), minutes: 60, direction: "max".into() },
            Goal { target: "other".into(), kind: "category".into(), minutes: 45, direction: "max".into() },
        ];
        let progress = compute_goal_progress(&logs, &goals, week_start, now);
        assert_eq!(progress[0].used_secs, 1800);
        assert_eq!(progress[1].used_secs, 1800);
        assert!(progress[0].met && progress[1].met);
    }
}
