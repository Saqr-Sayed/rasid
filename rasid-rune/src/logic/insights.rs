//! Pure weekly insight aggregation for the Insights view.

use std::collections::{HashMap, HashSet};

use chrono::{Datelike, Local, TimeZone, Timelike};

use super::format::event_overlap;

#[derive(Debug, Clone)]
pub struct InsightLog {
    pub app_name: String,
    pub friendly_name: String,
    pub site: String,
    pub site_friendly: String,
    pub category: String,
    pub event_type: String,
    pub detail: String,
    pub start_time: i64,
    pub duration: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Insights {
    pub week_total: i64,
    pub prev_week_total: i64,
    pub active_days: u32,
    pub top_app: Option<(String, i64)>,
    pub top_site: Option<(String, i64)>,
    pub top_category: Option<(String, i64)>,
    pub peak_hour: Option<u32>,
    pub longest_block: Option<(String, i64)>,
    pub switches: u32,
    pub night_total: i64,
    pub away_total: i64,
    pub heatmap: [[i64; 24]; 7],
}

fn app_label(l: &InsightLog) -> String {
    if l.friendly_name.is_empty() {
        l.app_name.clone()
    } else {
        l.friendly_name.clone()
    }
}

fn site_label(l: &InsightLog) -> String {
    if l.site_friendly.is_empty() {
        l.site.clone()
    } else {
        l.site_friendly.clone()
    }
}

fn total_secs(logs: &[InsightLog], from: i64, to: i64, now_sec: i64) -> i64 {
    if to <= from {
        return 0;
    }
    logs.iter()
        .filter(|l| l.event_type != "system")
        .map(|l| event_overlap(l.start_time, l.duration, now_sec, from, to - 1))
        .sum()
}

fn top_of(map: HashMap<String, i64>) -> Option<(String, i64)> {
    map.into_iter()
        .filter(|(k, secs)| !k.is_empty() && *secs > 0)
        .max_by(|(ka, sa), (kb, sb)| sa.cmp(sb).then_with(|| kb.cmp(ka)))
}

fn local_parts(ts: i64) -> (u32, chrono::NaiveDate) {
    Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|dt| (dt.hour(), dt.date_naive()))
        .unwrap_or((0, chrono::NaiveDate::from_ymd_opt(1970, 1, 1).unwrap()))
}

/// Summarize the selected week and compare it with the preceding week.
/// `logs` must include both weeks; entries outside the range are ignored.
pub fn compute_insights(logs: &[InsightLog], week_start: i64, now_sec: i64) -> Insights {
    let week_end = super::dates::add_days(week_start, 7);
    let prev_start = super::dates::add_days(week_start, -7);
    let week_total = total_secs(logs, week_start, week_end, now_sec);
    let prev_week_total = total_secs(logs, prev_start, week_start, now_sec);

    let mut apps: HashMap<String, i64> = HashMap::new();
    let mut sites: HashMap<String, i64> = HashMap::new();
    let mut cats: HashMap<String, i64> = HashMap::new();
    let mut hours: HashMap<u32, i64> = HashMap::new();
    let mut days: HashSet<chrono::NaiveDate> = HashSet::new();
    let mut current: Vec<(&InsightLog, i64, u32)> = Vec::new();
    let mut night_total = 0i64;
    let mut away_total = 0i64;
    let mut heatmap = [[0i64; 24]; 7];

    for l in logs {
        if l.event_type == "system" {
            if l.detail == "away" {
                away_total += event_overlap(
                    l.start_time,
                    l.duration,
                    now_sec,
                    week_start,
                    week_end - 1,
                );
            }
            continue;
        }
        let secs = event_overlap(
            l.start_time,
            l.duration,
            now_sec,
            week_start,
            week_end - 1,
        );
        if secs == 0 {
            continue;
        }
        let raw_end = l.start_time.saturating_add(
            l.duration
                .unwrap_or_else(|| (now_sec - l.start_time).max(0))
                .max(0),
        );
        let clip_start = l.start_time.max(week_start);
        let clip_end = raw_end.min(week_end);
        if clip_end > clip_start {
            let mut t = clip_start;
            while t < clip_end {
                let (hour, date) = local_parts(t);
                let dt = Local.timestamp_opt(t, 0).single();
                let sec_into_hour = dt
                    .map(|d| d.minute() * 60 + d.second())
                    .unwrap_or(0) as i64;
                let step = (3600 - sec_into_hour).max(1);
                let seg_end = clip_end.min(t.saturating_add(step));
                let part = (seg_end - t).max(0);
                heatmap[((date.weekday().num_days_from_monday() as usize) + 2) % 7]
                    [hour as usize] += part;
                days.insert(date);
                *hours.entry(hour).or_default() += part;
                if hour < 5 {
                    night_total += part;
                }
                t = seg_end;
            }
        }
        let (hour, _) = local_parts(clip_start);
        *apps.entry(app_label(l)).or_default() += secs;
        if !l.site.is_empty() {
            *sites.entry(site_label(l)).or_default() += secs;
        }
        let cat = if l.category.is_empty() { "other".to_string() } else { l.category.clone() };
        *cats.entry(cat).or_default() += secs;
        current.push((l, secs, hour));
    }

    let peak_hour = hours
        .into_iter()
        .max_by(|(ha, sa), (hb, sb)| sa.cmp(sb).then_with(|| hb.cmp(ha)))
        .map(|(h, _)| h);

    current.sort_by(|(a, _, _), (b, _, _)| {
        a.start_time.cmp(&b.start_time).then_with(|| a.app_name.cmp(&b.app_name))
    });
    let longest_block = current
        .iter()
        .max_by(|(a, sa, _), (b, sb, _)| {
            sa.cmp(sb).then_with(|| b.start_time.cmp(&a.start_time))
        })
        .map(|(l, secs, _)| {
            let label = if !l.site_friendly.is_empty() {
                l.site_friendly.clone()
            } else if !l.site.is_empty() {
                l.site.clone()
            } else {
                app_label(l)
            };
            (label, *secs)
        });
    let switches = current
        .windows(2)
        .filter(|pair| pair[0].0.app_name != pair[1].0.app_name)
        .count() as u32;

    Insights {
        week_total,
        prev_week_total,
        active_days: days.len() as u32,
        top_app: top_of(apps),
        top_site: top_of(sites),
        top_category: top_of(cats),
        peak_hour,
        longest_block,
        switches,
        night_total,
        away_total,
        heatmap,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn ts(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
        Local.with_ymd_and_hms(y, m, d, h, min, 0).unwrap().timestamp()
    }

    fn log(app: &str, site: &str, cat: &str, start: i64, dur: i64) -> InsightLog {
        InsightLog {
            app_name: app.into(),
            friendly_name: app.into(),
            site: site.into(),
            site_friendly: site.into(),
            category: cat.into(),
            event_type: "app".into(),
            detail: String::new(),
            start_time: start,
            duration: Some(dur),
        }
    }

    #[test]
    fn empty_logs_produce_zero_insights() {
        let ws = ts(2026, 12, 26, 0, 0);
        let got = compute_insights(&[], ws, ws + 3600);
        assert_eq!(got, Insights::default());
    }

    #[test]
    fn aggregates_week_against_previous_week() {
        // Saturday 2026-12-26 starts the week; previous Saturday is 2026-12-19.
        let ws = ts(2026, 12, 26, 0, 0);
        let logs = vec![
            log("Firefox", "youtube.com", "media", ws - 86_400, 600),
            log("Firefox", "youtube.com", "media", ts(2026, 12, 26, 9, 0), 1800),
            log("Code", "", "productivity", ts(2026, 12, 26, 10, 0), 2400),
            log("Spotify", "", "listening", ts(2026, 12, 27, 10, 0), 900),
            log("Firefox", "github.com", "browsing", ts(2026, 12, 27, 10, 20), 700),
        ];
        let got = compute_insights(&logs, ws, ws + 3 * 86_400);
        assert_eq!(got.week_total, 1800 + 2400 + 900 + 700);
        assert_eq!(got.prev_week_total, 600);
        assert_eq!(got.active_days, 2);
        assert_eq!(got.top_app, Some(("Firefox".into(), 1800 + 700)));
        assert_eq!(got.top_site, Some(("youtube.com".into(), 1800)));
        assert_eq!(got.top_category, Some(("productivity".into(), 2400)));
        assert_eq!(got.peak_hour, Some(10));
        assert_eq!(got.longest_block, Some(("Code".into(), 2400)));
        assert_eq!(got.switches, 3);
        assert_eq!(got.night_total, 0);
    }

    #[test]
    fn night_usage_and_system_events() {
        let ws = ts(2026, 12, 26, 0, 0);
        let mut system = log("", "", "", ts(2026, 12, 26, 2, 0), 3600);
        system.event_type = "system".into();
        let logs = vec![
            system,
            log("Firefox", "", "browsing", ts(2026, 12, 26, 1, 0), 1200),
        ];
        let got = compute_insights(&logs, ws, ws + 86_400);
        assert_eq!(got.week_total, 1200);
        assert_eq!(got.night_total, 1200);
        assert_eq!(got.peak_hour, Some(1));
    }
    #[test]
    fn cross_midnight_usage_is_split_across_days_and_hours() {
        let ws = ts(2026, 12, 26, 0, 0);
        let logs = vec![log("Firefox", "youtube.com", "media", ts(2026, 12, 26, 23, 0), 7200)];
        let got = compute_insights(&logs, ws, ws + 2 * 86_400);
        assert_eq!(got.week_total, 7200);
        assert_eq!(got.active_days, 2);
        assert_eq!(got.night_total, 3600);
        assert_eq!(got.heatmap[0][23], 3600);
        assert_eq!(got.heatmap[1][0], 3600);
    }

    #[test]
    fn cross_week_event_splits_between_totals() {
        let ws = ts(2026, 12, 26, 0, 0);
        let logs = vec![log("Firefox", "", "browsing", ts(2026, 12, 25, 23, 0), 7200)];
        let got = compute_insights(&logs, ws, ws + 86_400);
        assert_eq!(got.prev_week_total, 3600);
        assert_eq!(got.week_total, 3600);
        assert_eq!(got.heatmap[0][0], 3600);
    }

    #[test]
    fn heatmap_and_away_time_are_computed() {
        let week_start = ts(2026, 10, 10, 0, 0);
        let now = ts(2026, 10, 10, 15, 0);
        let mut logs = vec![log("firefox", "youtube.com", "media", ts(2026, 10, 10, 10, 0), 3600)];
        logs.push(InsightLog {
            app_name: String::new(),
            friendly_name: String::new(),
            site: String::new(),
            site_friendly: String::new(),
            category: String::new(),
            event_type: "system".into(),
            start_time: ts(2026, 10, 10, 12, 0),
            duration: Some(1800),
            detail: "away".into(),
        });
        let ins = compute_insights(&logs, week_start, now);
        assert_eq!(ins.week_total, 3600);
        assert_eq!(ins.away_total, 1800);
        assert_eq!(ins.heatmap[0][10], 3600);
        assert_eq!(ins.heatmap[0][12], 0);
    }
}
