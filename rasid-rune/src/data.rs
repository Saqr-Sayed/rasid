//! Snapshot fetching, background worker and settings mutations.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{Datelike, Local, TimeZone};
use rune::AppHandle;
use rune_notify::Notification;
use tokio::sync::mpsc::{self, UnboundedSender};
use rasid_core::db::LogEntry;

use crate::dbus_client::{CategoryInfo, DataClient};
use crate::i18n::{self, Lang};
use crate::logic::dates;
use crate::logic::format::event_duration;
use crate::logic::goals::{compute_goal_progress, Goal, GoalProgress};
use crate::logic::insights::{compute_insights, InsightLog, Insights};
use crate::logic::limits::{
    evaluate_limits, limit_streaks, limit_warnings, should_notify, DayLog, LimitRule, LimitStreak,
};
use crate::logic::overview::{
    compute_overview_for, ColumnData, ComputedOverview, OverviewPeriod,
};
use crate::{GroupBy, Period, State, View};

pub const REFRESH_INTERVAL_SECS: u64 = 5;

#[derive(Clone, Debug, PartialEq)]
pub struct QuerySpec {
    pub period: Period,
    pub selected_day: i64,
    pub week_offset: i64,
    pub group: GroupBy,
    pub query: String,
    pub settings_open: bool,
    pub analysis_open: bool,
    pub insights_open: bool,
    pub first_dow: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TimelineRow {
    pub id: i64,
    pub event_type: String,
    pub app_name: String,
    pub friendly_name: String,
    pub window_title: String,
    pub site: String,
    pub site_friendly: String,
    pub category: String,
    pub series: String,
    pub episode: String,
    pub detail: String,
    pub start_time: i64,
    pub end_time: Option<i64>,
    pub duration: Option<i64>,
}

impl TimelineRow {
    pub fn from_entry(e: &LogEntry) -> Self {
        Self {
            id: e.id,
            event_type: e.event_type.clone(),
            app_name: e.app_name.clone(),
            friendly_name: e.friendly_name.clone(),
            window_title: e.window_title.clone(),
            site: e.site.clone(),
            site_friendly: e.site_friendly.clone(),
            category: e.category.clone(),
            series: e.series.clone(),
            episode: e.episode.clone(),
            detail: e.detail.clone(),
            start_time: e.start_time,
            end_time: e.end_time,
            duration: e.duration,
        }
    }

    pub fn is_system(&self) -> bool {
        self.event_type == "system"
    }

    pub fn app_label(&self) -> String {
        if self.friendly_name.is_empty() {
            self.app_name.clone()
        } else {
            self.friendly_name.clone()
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BannerItem {
    pub kind: String,
    pub target: String,
    pub label: String,
    pub minutes: f64,
    /// Pre-limit warning (80–100%); exceeded banners have `false`.
    pub warning: bool,
}

impl BannerItem {
    pub fn key(&self) -> String {
        if self.warning {
            format!("warn:{}:{}", self.kind, self.target)
        } else {
            format!("{}:{}", self.kind, self.target)
        }
    }
}

/// Localized "limit exceeded" message shared by the banner and desktop notification.
pub fn banner_message(lang: Lang, b: &BannerItem) -> String {
    let target = if b.kind == "category" {
        i18n::category_label(lang, &b.target)
    } else {
        b.label.clone()
    };
    let key = if b.warning { "app.banner.approaching" } else { "app.banner.exceeded" };
    let minutes = format!("{:.0}", b.minutes);
    let localized = if minutes.parse::<i64>().is_ok() {
        i18n::num(lang, minutes.parse::<i64>().unwrap_or(0))
    } else {
        minutes.clone()
    };
    i18n::tf_count(
        lang,
        key,
        b.minutes.round() as i64,
        &[("target", &target), ("minutes", &localized)],
    )
}

/// Limit alerts that are due, updating the per-key 10-minute throttle table.
pub fn due_limit_notifications(
    banners: &[BannerItem],
    lang: Lang,
    last_sent: &mut HashMap<String, i64>,
    now_ms: i64,
) -> Vec<(String, String)> {
    let mut due = Vec::new();
    for b in banners {
        let key = b.key();
        let last = last_sent.get(&key).copied().unwrap_or(0);
        if should_notify(last, now_ms) {
            last_sent.insert(key.clone(), now_ms);
            due.push((key, banner_message(lang, b)));
        }
    }
    due
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub now: i64,
    pub lang_setting: String,
    pub theme_setting: String,
    pub summary_frequency: String,
    pub limits: Vec<LimitRule>,
    pub overview: Option<ComputedOverview>,
    pub report: Vec<(String, i64)>,
    pub content: Vec<(String, String, String, i64)>,
    pub logs: Vec<TimelineRow>,
    pub search_results: Vec<TimelineRow>,
    pub ribbon: Vec<(String, i64)>,
    pub usage: HashMap<String, i64>,
    pub banners: Vec<BannerItem>,
    pub warnings: Vec<BannerItem>,
    pub goals: Vec<Goal>,
    pub goal_progress: Vec<GoalProgress>,
    pub limit_streaks: Vec<LimitStreak>,
    pub category_rules: Vec<(i64, String, String, String, i64, i64)>,
    pub idle_threshold_seconds: i64,
    pub categories: Vec<CategoryInfo>,
    pub members: Vec<(i64, Vec<(String, String)>)>,
    pub known_apps: Vec<(String, String)>,
    pub known_sites: Vec<(String, String)>,
    pub ignored: Vec<(String, String)>,
    pub archived: Vec<(String, String)>,
    pub name_overrides: Vec<(String, String)>,
    pub site_overrides: Vec<(String, String)>,
    pub login_item_enabled: bool,
    pub login_item_supported: bool,
    pub insights: Option<Insights>,
    pub insight_rows: Arc<Vec<TimelineRow>>,
    pub focus_until: i64,
    pub focus_minutes: i64,
    pub storage_error: Option<String>,
    pub maintenance_error: Option<String>,
    pub week_start: i64,
    pub review_note: String,
    pub retention_months: i64,
}

impl Snapshot {
    /// Whether two snapshots render identically. `now` only affects an ongoing
    /// row's displayed duration, so skip redraws when the clock moved but
    /// nothing visible changed.
    pub fn same_visible_data(&self, other: &Snapshot) -> bool {
        let same = self.lang_setting == other.lang_setting
            && self.theme_setting == other.theme_setting
            && self.summary_frequency == other.summary_frequency
            && self.limits == other.limits
            && self.overview == other.overview
            && self.report == other.report
            && self.content == other.content
            && self.logs == other.logs
            && self.search_results == other.search_results
            && self.ribbon == other.ribbon
            && self.usage == other.usage
            && self.banners == other.banners
            && self.warnings == other.warnings
            && self.goals == other.goals
            && self.goal_progress == other.goal_progress
            && self.limit_streaks == other.limit_streaks
            && self.category_rules == other.category_rules
            && self.idle_threshold_seconds == other.idle_threshold_seconds
            && self.categories == other.categories
            && self.members == other.members
            && self.known_apps == other.known_apps
            && self.known_sites == other.known_sites
            && self.ignored == other.ignored
            && self.archived == other.archived
            && self.name_overrides == other.name_overrides
            && self.site_overrides == other.site_overrides
            && self.login_item_enabled == other.login_item_enabled
            && self.login_item_supported == other.login_item_supported
            && self.insights == other.insights
            && (Arc::ptr_eq(&self.insight_rows, &other.insight_rows) || self.insight_rows == other.insight_rows)
            && self.focus_until == other.focus_until
            && self.focus_minutes == other.focus_minutes
            && self.storage_error == other.storage_error
            && self.maintenance_error == other.maintenance_error
            && self.week_start == other.week_start
            && self.review_note == other.review_note
            && self.retention_months == other.retention_months;
        if !same {
            return false;
        }
        self.now == other.now
            || !(self.has_ongoing_row()
                || other.has_ongoing_row()
                || self.focus_active()
                || other.focus_active())
    }

    pub fn focus_active(&self) -> bool {
        self.focus_until > self.now
    }

    fn has_ongoing_row(&self) -> bool {
        self.logs
            .iter()
            .chain(self.search_results.iter())
            .any(|r| !r.is_system() && (r.duration.is_none() || r.end_time.is_none()))
    }
}

#[derive(Debug)]
pub enum WorkerMsg {
    Refresh(QuerySpec),
    Mutate(Command),
    Tick,
}

#[derive(Debug)]
pub enum Command {
    SetLang(String),
    SetTheme(String),
    SetSummaryFrequency(String),
    ResetLimitSnoozes,
    AddCategory(String, String),
    RenameCategory(i64, String),
    RecolorCategory(i64, String),
    DeleteCategory(i64),
    AddMember(i64, String, String),
    DeleteMember(String, String),
    SetLimit(String, String, i64),
    SetLimitSchedule(String, String, i64, i64, i64, i64),
    SetLimitSnooze(String, i64),
    RemoveLimit(String),
    SetGoal(String, String, i64, String),
    RemoveGoal(String),
    SetCategoryRule(String, String, String, i64, i64),
    RemoveCategoryRule(i64),
    SetIdleThreshold(i64),
    RenameApp(String, String),
    RevertApp(String),
    RenameSite(String, String),
    RevertSite(String),
    Ignore(String, String),
    Restore(String, String),
    Archive(String, String),
    Unarchive(String, String),
    RenameSeries(String, String),
    SetLoginItem(bool),
    SetFocusUntil(i64),
    SetFocusMinutes(i64),
    BackupDatabase(String),
    ExportCsv(String, i64, i64),
    ExportJson(String, i64, i64),
    ImportJson(String),
    RestoreDatabase(String, bool),
    SetRetention(i64),
    PruneLogs,
    SetReviewNote(i64, String),
}

impl Command {
    /// Commands that change stored activity rows (categories, overrides,
    /// reclassification) or reports derived from them.
    fn invalidates_data(&self) -> bool {
        matches!(
            self,
            Command::RenameCategory(..)
                | Command::DeleteCategory(..)
                | Command::AddMember(..)
                | Command::DeleteMember(..)
                | Command::SetCategoryRule(..)
                | Command::RemoveCategoryRule(..)
                | Command::RenameApp(..)
                | Command::RevertApp(..)
                | Command::RenameSite(..)
                | Command::RevertSite(..)
                | Command::RenameSeries(..)
        )
    }

    /// Commands that change the settings-side caches (members, known lists,
    /// overrides, ignore/archive lists).
    fn invalidates_settings(&self) -> bool {
        matches!(
            self,
            Command::AddCategory(..)
                | Command::DeleteCategory(..)
                | Command::AddMember(..)
                | Command::DeleteMember(..)
                | Command::RenameApp(..)
                | Command::RevertApp(..)
                | Command::RenameSite(..)
                | Command::RevertSite(..)
                | Command::Ignore(..)
                | Command::Restore(..)
                | Command::Archive(..)
                | Command::Unarchive(..)
        )
    }

    pub async fn apply(self, client: &DataClient) {
        match self {
            Command::SetLang(v) => client.set_setting("lang", &v).await,
            Command::SetTheme(v) => client.set_setting("theme", &v).await,
            Command::SetSummaryFrequency(v) => {
                client.set_setting("summary_frequency", &normalize_summary_frequency(&v)).await;
            }
            Command::ResetLimitSnoozes => client.reset_limit_snoozes().await,
            Command::AddCategory(name, color) => {
                client.add_category(&name, &color).await;
            }
            Command::RenameCategory(id, name) => client.rename_category(id, &name).await,
            Command::RecolorCategory(id, color) => client.set_category_color(id, &color).await,
            Command::DeleteCategory(id) => {
                client.delete_category(id).await;
            }
            Command::AddMember(id, kind, target) => {
                client.add_category_member(id, &kind, &target).await;
            }
            Command::DeleteMember(kind, target) => {
                client.delete_category_member(&kind, &target).await;
            }
            Command::SetLimit(target, kind, minutes) => {
                client.set_limit(&target, &kind, minutes).await;
            }
            Command::SetLimitSchedule(target, kind, minutes, start, end, mask) => {
                client
                    .set_limit_schedule(&target, &kind, minutes, start, end, mask)
                    .await;
            }
            Command::SetLimitSnooze(target, until) => {
                client.set_limit_snooze(&target, until).await;
            }
            Command::RemoveLimit(target) => client.remove_limit(&target).await,
            Command::SetGoal(target, kind, minutes, direction) => {
                client.set_goal(&target, &kind, minutes, &direction).await;
            }
            Command::RemoveGoal(target) => client.remove_goal(&target).await,
            Command::SetCategoryRule(category, field, pattern, is_regex, priority) => {
                let _ = client
                    .set_category_rule(&category, &field, &pattern, is_regex, priority)
                    .await;
            }
            Command::RemoveCategoryRule(id) => client.remove_category_rule(id).await,
            Command::SetIdleThreshold(seconds) => {
                let _ = client
                    .set_setting("idle_threshold_seconds", &seconds.to_string())
                    .await;
            }
            Command::RenameApp(id, name) => client.set_name_override(&id, &name).await,
            Command::RevertApp(id) => client.remove_name_override(&id).await,
            Command::RenameSite(site, name) => client.set_site_override(&site, &name).await,
            Command::RevertSite(site) => client.remove_site_override(&site).await,
            Command::Ignore(kind, target) => client.ignore_target(&kind, &target).await,
            Command::Restore(kind, target) => client.unignore_target(&kind, &target).await,
            Command::Archive(kind, target) => client.archive_target(&kind, &target).await,
            Command::Unarchive(kind, target) => client.unarchive_target(&kind, &target).await,
            Command::RenameSeries(old, new) => client.rename_series(&old, &new).await,
            Command::SetLoginItem(enabled) => {
                #[cfg(target_os = "linux")]
                {
                    // The daemon owns the XDG autostart entry (Exec=rasid-daemon).
                    let flag = if enabled { "--install" } else { "--uninstall" };
                    let _ = std::process::Command::new(linux_daemon_binary())
                        .arg(flag)
                        .status();
                }
                #[cfg(not(target_os = "linux"))]
                {
                    let _ = rune::set_login_item(enabled);
                }
            }
            Command::SetFocusUntil(until) => {
                client.set_setting("focus_until", &until.max(0).to_string()).await;
            }
            Command::SetFocusMinutes(minutes) => {
                client.set_setting("focus_minutes", &minutes.to_string()).await;
            }
            Command::SetRetention(months) => {
                let value = if matches!(months, 3 | 6 | 12) { months } else { 0 };
                client.set_setting("retention_months", &value.to_string()).await;
            }
            Command::SetReviewNote(week, note) => {
                client.set_setting(&format!("review_note:{week}"), &note).await;
            }
            Command::BackupDatabase(_)
            | Command::ExportCsv(_, _, _)
            | Command::ExportJson(_, _, _)
            | Command::ImportJson(_)
            | Command::RestoreDatabase(_, _)
            | Command::PruneLogs => {}
        }
    }
}

pub fn local_db_path() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_default()
        .join("rasid")
        .join("activity.db")
}

#[cfg(target_os = "linux")]
fn linux_autostart_path() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_default()
        .join(".config/autostart/rasid.desktop")
}

#[cfg(target_os = "linux")]
fn preferred_daemon_binary(override_path: Option<PathBuf>, current: Option<PathBuf>) -> PathBuf {
    if let Some(path) = override_path.filter(|p| p.is_file()) {
        return path;
    }
    if let Some(current) = current {
        let sibling = current.with_file_name("rasid-daemon");
        if sibling.exists() {
            return sibling;
        }
    }
    PathBuf::from("rasid-daemon")
}

#[cfg(target_os = "linux")]
fn linux_daemon_binary() -> PathBuf {
    preferred_daemon_binary(
        std::env::var_os("RASID_DAEMON_BIN").map(PathBuf::from),
        std::env::current_exe().ok(),
    )
}

/// Read saved `lang`/`theme` straight from SQLite for the first frame, so the UI
/// doesn't start in the locale-derived default and then switch once the worker replies.
pub fn saved_preferences(db_path: &Path) -> (Option<String>, Option<String>) {
    if !db_path.is_file() {
        return (None, None);
    }
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
        | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let Ok(conn) = rusqlite::Connection::open_with_flags(db_path, flags) else {
        return (None, None);
    };
    let _ = conn.busy_timeout(Duration::from_millis(150));
    let read = |key: &str| -> Option<String> {
        conn.query_row(
            "SELECT value FROM settings WHERE key=?1",
            [key],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
    };
    let lang = read("lang").filter(|v| matches!(v.as_str(), "auto" | "ar" | "en"));
    let theme = read("theme").filter(|v| matches!(v.as_str(), "system" | "light" | "dark" | "contrast"));
    (lang, theme)
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn year_of(ts: i64) -> i32 {
    Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|dt| dt.year())
        .unwrap_or(1970)
}

fn day_num(ts: i64) -> u32 {
    Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|dt| dt.day())
        .unwrap_or(0)
}

fn month_num(ts: i64) -> u32 {
    Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|dt| dt.month())
        .unwrap_or(1)
}

pub const DEFAULT_FOCUS_MINUTES: i64 = 45;
pub const DEFAULT_IDLE_SECONDS: i64 = 300;

/// Idle/away threshold stored in settings, clamped to 1–3600 seconds.
pub fn parse_idle_threshold(raw: Option<&str>) -> i64 {
    match raw.and_then(|v| v.trim().parse::<i64>().ok()) {
        Some(v) if (1..=3600).contains(&v) => v,
        _ => DEFAULT_IDLE_SECONDS,
    }
}

/// Focus duration stored in settings; invalid or out-of-range values fall back to 45 minutes.
pub fn parse_focus_minutes(raw: Option<&str>) -> i64 {
    match raw.and_then(|v| v.trim().parse::<i64>().ok()) {
        Some(m) if (15..=120).contains(&m) => m,
        _ => DEFAULT_FOCUS_MINUTES,
    }
}

pub fn normalize_summary_frequency(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "daily" => "daily",
        "weekly" => "weekly",
        _ => "off",
    }.to_string()
}

pub fn focus_expired(until: i64, now: i64) -> bool {
    until > 0 && now >= until
}

pub fn parse_retention(raw: &str) -> i64 {
    match raw.trim().parse::<i64>().ok() {
        Some(m) if matches!(m, 3 | 6 | 12) => m,
        _ => 0,
    }
}

fn to_insight_log(e: &LogEntry) -> InsightLog {
    InsightLog {
        app_name: e.app_name.clone(),
        friendly_name: e.friendly_name.clone(),
        site: e.site.clone(),
        site_friendly: e.site_friendly.clone(),
        category: e.category.clone(),
        event_type: e.event_type.clone(),
        start_time: e.start_time,
        duration: e.duration,
        detail: e.detail.clone(),
    }
}

fn to_day_log(e: &LogEntry) -> DayLog {
    DayLog {
        app_name: e.app_name.clone(),
        category: e.category.clone(),
        site: e.site.clone(),
        event_type: e.event_type.clone(),
        start_time: e.start_time,
        duration: e.duration,
    }
}

/// Worker-side cache: wide ranges stay as compact `DayLog`s, while
/// settings-only data is fetched on demand and reused while polling.
#[derive(Default)]
pub struct HeavyCache {
    year_key: i32,
    year_loaded: bool,
    year: Vec<DayLog>,
    hist_from: i64,
    hist_to: i64,
    hist: Vec<DayLog>,
    settings_loaded: bool,
    settings_stale: bool,
    settings_was_open: bool,
    members: Vec<(i64, Vec<(String, String)>)>,
    known_apps: Vec<(String, String)>,
    known_sites: Vec<(String, String)>,
    ignored: Vec<(String, String)>,
    archived: Vec<(String, String)>,
    name_overrides: Vec<(String, String)>,
    site_overrides: Vec<(String, String)>,
    report: Vec<(String, i64)>,
    content: Vec<(String, String, String, i64)>,
    insights_loaded: bool,
    insights_from: i64,
    insights_to: i64,
    insights_revision: i64,
    insights_entries: Vec<LogEntry>,
    insights_rows: Arc<Vec<TimelineRow>>,
}

impl HeavyCache {
    pub fn invalidate_settings(&mut self) {
        self.settings_stale = true;
    }

    pub fn invalidate_data(&mut self) {
        self.year_loaded = false;
        self.year.clear();
        self.hist.clear();
        self.insights_loaded = false;
        self.insights_from = 0;
        self.insights_to = 0;
        self.insights_revision = 0;
        self.insights_entries.clear();
        self.insights_rows = Arc::new(Vec::new());
    }

    pub fn needs_insights_refetch(&self, from: i64, to: i64, revision: i64) -> bool {
        !self.insights_loaded
            || self.insights_from != from
            || self.insights_to != to
            || self.insights_revision != revision
    }
}

async fn fetch_members(
    client: &DataClient,
    categories: &[CategoryInfo],
) -> Vec<(i64, Vec<(String, String)>)> {
    let mut tasks = tokio::task::JoinSet::new();
    for c in categories {
        let client = client.clone();
        let id = c.id;
        tasks.spawn(async move { (id, client.get_category_members(id).await) });
    }
    let mut by_id = HashMap::new();
    while let Some(result) = tasks.join_next().await {
        if let Ok((id, members)) = result {
            by_id.insert(id, members);
        }
    }
    categories
        .iter()
        .map(|c| (c.id, by_id.remove(&c.id).unwrap_or_default()))
        .collect()
}

pub async fn fetch_snapshot(
    client: &DataClient,
    spec: &QuerySpec,
    cache: &mut HeavyCache,
) -> Snapshot {
    let now = now_secs();
    let today_mid = dates::start_of_day(now);
    let sel_mid = if spec.selected_day > 0 {
        spec.selected_day
    } else {
        today_mid
    };
    let first_dow = spec.first_dow % 7;
    let days = dates::days_of_week_for(spec.week_offset, first_dow);
    let (d_from, d_to) = dates::day_range(sel_mid);
    let cur = dates::days_of_week_for(0, first_dow);
    let (w_from, _) = dates::day_range(days[0]);
    let (_, w_to) = dates::day_range(days[6]);
    let (cur_from, _) = dates::day_range(cur[0]);
    let week_start = dates::start_of_day(cur[0]);
    let (_, cur_to) = dates::day_range(cur[6]);
    let (m_from, m_to) = dates::month_range(sel_mid);
    let (nm_from, nm_to) = dates::month_range(now);
    let (y_from, y_to) = dates::year_range(sel_mid);
    let (h_from, _) = dates::day_range(dates::days_of_week_for(7, first_dow)[0]);
    let (_, h_to) = dates::day_range(dates::days_of_week_for(1, first_dow)[6]);
    let prev_week = dates::days_of_week_for(1, first_dow);
    let (i_from, _) = dates::day_range(prev_week[0]);
    let (_, i_to) = dates::day_range(cur[6]);
    let y_key = year_of(sel_mid);

    let need_year = !cache.year_loaded || cache.year_key != y_key;
    let need_hist = cache.hist_from != h_from || cache.hist_to != h_to || cache.hist.is_empty();
    let need_today_extra = sel_mid != today_mid;
    let need_month = spec.period == Period::Month;
    let need_now_month = spec.period == Period::Week;
    let need_cur_week = spec.week_offset != 0;
    let insights_revision = if spec.insights_open {
        client.activity_revision().await
    } else {
        0
    };
    let need_insights =
        spec.insights_open && cache.needs_insights_refetch(i_from, i_to, insights_revision);
    let (a_from, a_to) = match spec.period {
        Period::Day => (d_from, d_to),
        Period::Week => (w_from, w_to),
        Period::Month => (m_from, m_to),
    };

    let query = spec.query.trim().to_string();
    let (ranges, meta, analysis, search_entries) = tokio::join!(
        async {
            tokio::join!(
                client.get_limit_schedules(),
                client.get_timeline(d_from, d_to),
                async {
                    if need_today_extra {
                        let today_end = dates::add_days(today_mid, 1) - 1;
                        client.get_timeline(today_mid, today_end).await
                    } else {
                        Vec::new()
                    }
                },
                client.get_timeline(w_from, w_to),
                async {
                    if need_cur_week {
                        client.get_timeline(cur_from, cur_to).await
                    } else {
                        Vec::new()
                    }
                },
                async {
                    if need_month {
                        client.get_timeline(m_from, m_to).await
                    } else {
                        Vec::new()
                    }
                },
                async {
                    if need_now_month {
                        client.get_timeline(nm_from, nm_to).await
                    } else {
                        Vec::new()
                    }
                },
                async {
                    if need_year {
                        client.get_summary_logs(y_from, y_to).await
                    } else {
                        Vec::new()
                    }
                },
                async {
                    if need_hist {
                        client.get_summary_logs(h_from, h_to).await
                    } else {
                        Vec::new()
                    }
                },
                async {
                    if need_insights {
                        client.get_timeline(i_from, i_to).await
                    } else {
                        Vec::new()
                    }
                },
            )
        },
        async {
            tokio::join!(
                client.get_setting("lang"),
                client.get_setting("theme"),
                client.get_setting("summary_frequency"),
                client.get_categories(),
                client.get_setting("focus_until"),
                client.get_setting("focus_minutes"),
                async {
                    if spec.settings_open || spec.insights_open {
                        client.get_goals().await
                    } else {
                        Vec::new()
                    }
                },
                async {
                    if spec.settings_open {
                        client.get_category_rules().await
                    } else {
                        Vec::new()
                    }
                },
                client.get_setting("idle_threshold_seconds"),
                client.get_storage_error(),
                client.get_setting("retention_months"),
                async {
                    if spec.insights_open {
                        client.get_setting(&format!("review_note:{week_start}")).await
                    } else {
                        String::new()
                    }
                },
            )
        },
        async {
            if !spec.analysis_open {
                return (Vec::new(), Vec::new());
            }
            match spec.group {
                GroupBy::Series => (Vec::new(), client.get_content(a_from, a_to).await),
                _ => (
                    client.get_report(a_from, a_to, spec.group.id()).await,
                    Vec::new(),
                ),
            }
        },
        async {
            if query.is_empty() {
                Vec::new()
            } else {
                client.search(&query).await
            }
        },
    );
    let (schedule_rows, day, today_extra, week, cur_week, month, now_month, year_new, hist_new, insight_new) = ranges;
    let (lang_setting, theme_setting, summary_frequency_raw, categories, focus_until_raw, focus_minutes_raw, goal_rows, category_rules, idle_raw, storage_err_raw, retention_raw, review_note) = meta;
    let limits: Vec<LimitRule> = schedule_rows.into_iter().map(LimitRule::from_schedule).collect();
    let goals: Vec<Goal> = goal_rows.into_iter().map(Goal::from_tuple).collect();
    let (report_new, content_new) = analysis;
    if need_year {
        cache.year_key = y_key;
        cache.year_loaded = true;
        cache.year = year_new;
    }
    if need_hist {
        cache.hist_from = h_from;
        cache.hist_to = h_to;
        cache.hist = hist_new;
    }
    if need_insights {
        cache.insights_loaded = true;
        cache.insights_from = i_from;
        cache.insights_to = i_to;
        cache.insights_revision = insights_revision;
        cache.insights_entries = insight_new;
        let week_end = dates::add_days(week_start, 7);
        let mut rows: Vec<TimelineRow> = cache
            .insights_entries
            .iter()
            .filter(|e| {
                let dur = e.duration.unwrap_or((now - e.start_time).max(0)).max(0);
                e.event_type != "system"
                    && e.start_time < week_end
                    && e.start_time.saturating_add(dur) > week_start
            })
            .map(TimelineRow::from_entry)
            .collect();
        rows.sort_by(|a, b| b.start_time.cmp(&a.start_time).then_with(|| b.id.cmp(&a.id)));
        cache.insights_rows = Arc::new(rows);
    }

    let day_logs: Vec<DayLog> = day.iter().map(to_day_log).collect();
    let today_entries: &[LogEntry] = if need_today_extra { &today_extra } else { &day };
    let today_logs: Vec<DayLog> = today_entries.iter().map(to_day_log).collect();
    let week_logs: Vec<DayLog> = week.iter().map(to_day_log).collect();
    let cur_week_logs: Vec<DayLog> = if need_cur_week {
        cur_week.iter().map(to_day_log).collect()
    } else {
        week_logs.clone()
    };
    let now_month_logs: Vec<DayLog> = now_month.iter().map(to_day_log).collect();
    let over = evaluate_limits(&today_logs, &limits, now);
    let warning_map = limit_warnings(&today_logs, &limits, now);
    let labels_for = |kind: &str, target: &str| -> String {
        if kind == "app" {
            today_entries
                .iter()
                .find(|e| e.app_name == target)
                .map(|e| {
                    if e.friendly_name.is_empty() {
                        target.to_string()
                    } else {
                        e.friendly_name.clone()
                    }
                })
                .unwrap_or_else(|| target.to_string())
        } else if kind == "site" {
            today_entries
                .iter()
                .find(|e| e.site.eq_ignore_ascii_case(target) && !e.site_friendly.is_empty())
                .map(|e| e.site_friendly.clone())
                .unwrap_or_else(|| target.to_string())
        } else {
            target.to_string()
        }
    };
    let build_alerts = |map: HashMap<String, f64>, warning: bool| -> Vec<BannerItem> {
        let mut items: Vec<BannerItem> = map
            .into_iter()
            .filter_map(|(key, minutes)| {
                let (kind, target) = key.split_once(':')?;
                let rule = limits.iter().find(|r| r.key() == key)?;
                if rule.is_snoozed(now) {
                    return None;
                }
                Some(BannerItem {
                    kind: kind.to_string(),
                    target: target.to_string(),
                    label: labels_for(kind, target),
                    minutes,
                    warning,
                })
            })
            .collect();
        items.sort_by(|a, b| a.key().cmp(&b.key()));
        items
    };
    let banners = build_alerts(over, false);
    let warnings = build_alerts(warning_map, true);

    let logic_period = match spec.period {
        Period::Day => OverviewPeriod::Day,
        Period::Week => OverviewPeriod::Week,
        Period::Month => OverviewPeriod::Month,
    };
    // Today is always fetched live; overlay it in place on the cached selected
    // year so the current day/month columns stay fresh without cloning 100k rows.
    if y_key == year_of(today_mid) {
        let tomorrow = dates::add_days(today_mid, 1);
        cache.year.retain_mut(|l| {
            if l.start_time >= tomorrow { return true; }
            let end = match l.duration {
                Some(d) => l.start_time.saturating_add(d.max(0)),
                None => now.max(l.start_time),
            };
            if end <= today_mid { return true; }
            if l.start_time < today_mid {
                l.duration = Some(today_mid.saturating_sub(l.start_time));
                return true;
            }
            false
        });
        cache.year.extend(today_logs.iter().cloned());
    }
    let overview = compute_overview_for(
        logic_period,
        &days,
        sel_mid,
        today_mid,
        &day_logs,
        &week_logs,
        &cache.year,
        &now_month_logs,
        &cache.hist,
        &cur_week_logs,
        &limits,
        now,
        first_dow,
    );
    let (insights, goal_progress, limit_streaks) = if spec.insights_open {
        let insight_entries = &cache.insights_entries;
        let insight_logs: Vec<InsightLog> = insight_entries.iter().map(to_insight_log).collect();
        let insight_day_logs: Vec<DayLog> = insight_entries.iter().map(to_day_log).collect();
        let insights = Some(compute_insights(&insight_logs, week_start, now));
        let progress = compute_goal_progress(&insight_logs, &goals, week_start, now);
        let streaks = limit_streaks(&insight_day_logs, &limits, week_start, now);
        (insights, progress, streaks)
    } else {
        (None, Vec::new(), Vec::new())
    };

    if spec.settings_open && !cache.settings_was_open {
        cache.settings_stale = true;
    }
    cache.settings_was_open = spec.settings_open;
    if spec.settings_open && (cache.settings_stale || !cache.settings_loaded) {
        let (known_apps, known_sites, ignored, archived, name_overrides, site_overrides) = tokio::join!(
            client.get_known_apps(),
            client.get_known_sites(),
            client.list_ignored(),
            client.list_archived(),
            client.get_name_overrides(),
            client.get_site_overrides(),
        );
        let members = fetch_members(client, &categories).await;
        cache.members = members;
        cache.known_apps = known_apps;
        cache.known_sites = known_sites;
        cache.ignored = ignored;
        cache.archived = archived;
        cache.name_overrides = name_overrides;
        cache.site_overrides = site_overrides;
        cache.settings_loaded = true;
        cache.settings_stale = false;
    }

    if spec.analysis_open {
        cache.report = report_new.into_iter().map(|(k, s)| (k, s.max(0))).collect();
        cache.content = content_new
            .into_iter()
            .map(|(b, s, n, secs)| (b, s, n, secs.max(0)))
            .collect();
    }

    let search_results: Vec<TimelineRow> = search_entries
        .iter()
        .map(TimelineRow::from_entry)
        .collect();

    let period_entries: &[LogEntry] = match spec.period {
        Period::Day => &day,
        Period::Week => &week,
        Period::Month => &month,
    };
    let mut logs: Vec<TimelineRow> = period_entries.iter().map(TimelineRow::from_entry).collect();
    logs.sort_by(|a, b| b.start_time.cmp(&a.start_time).then_with(|| b.id.cmp(&a.id)));
    let mut ribbon_map: HashMap<String, i64> = HashMap::new();
    for e in period_entries {
        if e.event_type == "system" {
            continue;
        }
        let cat = if e.category.is_empty() {
            "other".to_string()
        } else {
            e.category.clone()
        };
        *ribbon_map.entry(cat).or_default() += event_duration(e.start_time, e.duration, now).max(0);
    }
    let mut ribbon: Vec<(String, i64)> = ribbon_map.into_iter().collect();
    ribbon.sort_by(|a, b| b.1.cmp(&a.1));

    let mut usage: HashMap<String, i64> = HashMap::new();
    for e in today_entries {
        if e.event_type == "system" {
            continue;
        }
        let secs = event_duration(e.start_time, e.duration, now).max(0);
        let cat = if e.category.is_empty() {
            "other".to_string()
        } else {
            e.category.clone()
        };
        *usage.entry(format!("category:{cat}")).or_default() += secs;
        *usage.entry(format!("app:{}", e.app_name)).or_default() += secs;
        if !e.site.is_empty() {
            *usage.entry(format!("site:{}", e.site.to_lowercase())).or_default() += secs;
        }
    }

    Snapshot {
        now,
        lang_setting: if lang_setting.is_empty() { "auto".into() } else { lang_setting },
        theme_setting: if theme_setting.is_empty() { "system".into() } else { theme_setting },
        summary_frequency: normalize_summary_frequency(&summary_frequency_raw),
        limits,
        overview: Some(overview),
        report: cache.report.clone(),
        content: cache.content.clone(),
        logs,
        search_results,
        ribbon,
        usage,
        banners,
        warnings,
        goals,
        goal_progress,
        limit_streaks,
        category_rules,
        idle_threshold_seconds: parse_idle_threshold(Some(&idle_raw)),
        categories,
        members: cache.members.clone(),
        known_apps: cache.known_apps.clone(),
        known_sites: cache.known_sites.clone(),
        ignored: cache.ignored.clone(),
        archived: cache.archived.clone(),
        name_overrides: cache.name_overrides.clone(),
        site_overrides: cache.site_overrides.clone(),
        login_item_enabled: false,
        login_item_supported: false,
        insights,
        insight_rows: cache.insights_rows.clone(),
        focus_until: focus_until_raw.trim().parse::<i64>().unwrap_or(0).max(0),
        focus_minutes: parse_focus_minutes(Some(&focus_minutes_raw)),
        storage_error: (!storage_err_raw.is_empty()).then_some(storage_err_raw),
        maintenance_error: None,
        week_start,
        review_note,
        retention_months: parse_retention(&retention_raw),
    }
}

pub fn spawn_worker(handle: AppHandle<State>, initial_spec: QuerySpec) -> UnboundedSender<WorkerMsg> {
    let (tx, mut rx) = mpsc::unbounded_channel::<WorkerMsg>();
    let worker_tx = tx.clone();
    // A dedicated OS thread keeps this long-lived runtime off Rune's shared task pool.
    let _ = std::thread::Builder::new()
        .name("rasid-data-worker".into())
        .spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(_) => return,
            };
            rt.block_on(async move {
                let client = DataClient::connect().await;
                // Daemon window switches wake an immediate refresh; local DB mode polls every 5s.
                if client.is_live() {
                    let signal_client = client.clone();
                    let signal_tx = tx.clone();
                    tokio::spawn(async move {
                        signal_client
                            .watch_window_changed(|| {
                                let _ = signal_tx.send(WorkerMsg::Tick);
                            })
                            .await;
                    });
                }

                let mut spec = Some(initial_spec);
                let mut cache = HeavyCache::default();
                let mut timer = tokio::time::interval(Duration::from_secs(REFRESH_INTERVAL_SECS));
                timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                // The first interval tick is immediate; skip it so the initial fetch starts right away.
                timer.tick().await;

                let mut first = true;
                let mut notified_once = false;
                let mut last_notified: HashMap<String, i64> = HashMap::new();
                let mut last_warned: HashMap<String, i64> = HashMap::new();
                let mut maintenance_error: Option<String> = None;
                let mut login_dirty = true;
                let mut login_enabled = false;
                let mut login_supported = false;
                loop {
                    if !first {
                        tokio::select! {
                            msg = rx.recv() => {
                                let Some(msg) = msg else { break };
                                let typing = is_typing_refresh(&spec, &msg);
                                let (login, outcome) = apply_msg(&client, &mut spec, &mut cache, msg).await;
                                login_dirty |= login;
                                apply_maintenance_outcome(&mut maintenance_error, outcome);
                                while let Ok(msg) = rx.try_recv() {
                                    let (login, outcome) = apply_msg(&client, &mut spec, &mut cache, msg).await;
                                    login_dirty |= login;
                                    apply_maintenance_outcome(&mut maintenance_error, outcome);
                                }
                                if typing {
                                    // Coalesce fast keystrokes so search hits SQLite once the query settles.
                                    let mut deadline = tokio::time::Instant::now() + Duration::from_millis(180);
                                    loop {
                                        match tokio::time::timeout_at(deadline, rx.recv()).await {
                                            Ok(Some(msg)) => {
                                                let (login, outcome) = apply_msg(&client, &mut spec, &mut cache, msg).await;
                                                login_dirty |= login;
                                                apply_maintenance_outcome(&mut maintenance_error, outcome);
                                                deadline = tokio::time::Instant::now() + Duration::from_millis(180);
                                            }
                                            _ => break,
                                        }
                                    }
                                }
                            }
                            _ = timer.tick() => {}
                        }
                    }
                    first = false;
                    if login_dirty {
                        #[cfg(target_os = "linux")]
                        {
                            login_enabled = linux_autostart_path().exists();
                            login_supported = true;
                        }
                        #[cfg(not(target_os = "linux"))]
                        {
                            let status = rune::login_item_status();
                            login_enabled = status.is_enabled();
                            login_supported = crate::logic::platform::login_item_supported(
                                status,
                                cfg!(target_os = "macos"),
                            );
                        }
                        login_dirty = false;
                    }
                    if let Some(current) = &spec {
                        let mut snap = fetch_snapshot(&client, current, &mut cache).await;
                        snap.login_item_enabled = login_enabled;
                        snap.login_item_supported = login_supported;
                        snap.maintenance_error = maintenance_error.clone();
                        let lang = i18n::resolve_lang(&snap.lang_setting);
                        let mut focus_finished = false;
                        if focus_expired(snap.focus_until, snap.now) {
                            snap.focus_until = 0;
                            client.set_setting("focus_until", "0").await;
                            focus_finished = notified_once;
                        }
                        // Match Tauri: the initial load is quiet; alerts fire on later refreshes.
                        let due = if notified_once {
                            let now_ms = now_millis();
                            let mut alerts = due_limit_notifications(
                                &snap.banners,
                                lang,
                                &mut last_notified,
                                now_ms,
                            );
                            alerts.extend(due_limit_notifications(
                                &snap.warnings,
                                lang,
                                &mut last_warned,
                                now_ms,
                            ));
                            alerts
                        } else {
                            Vec::new()
                        };
                        notified_once = true;
                        handle.update_if(move |s, tx| {
                            let changed = s.apply_snapshot(snap);
                            if changed {
                                tx.instant();
                            }
                            changed
                        });
                        for (key, body) in due {
                            let title = i18n::t(lang, "app.brand");
                            let notification = Notification::new(format!("limit:{key}"), title)
                                .body(body)
                                .group("limits")
                                .sound(true);
                            rune_notify::post(&notification);
                        }
                        if focus_finished {
                            let notification = Notification::new(
                                "focus:done",
                                i18n::t(lang, "app.brand"),
                            )
                            .body(i18n::t(lang, "focus.completed"))
                            .group("focus")
                            .sound(true);
                            rune_notify::post(&notification);
                        }
                    }
                }
            });
        });
    worker_tx
}

fn apply_maintenance_outcome(
    slot: &mut Option<String>,
    outcome: Option<Result<(), String>>,
) {
    if let Some(result) = outcome {
        match result {
            Ok(()) => *slot = None,
            Err(err) => {
                eprintln!("rasid-rune: maintenance failed: {err}");
                *slot = Some(err);
            }
        }
    }
}

fn is_typing_refresh(spec: &Option<QuerySpec>, msg: &WorkerMsg) -> bool {
    matches!(
        (spec, msg),
        (Some(cur), WorkerMsg::Refresh(next))
            if cur.query.trim() != next.query.trim() && !next.query.trim().is_empty()
    )
}

/// Returns (login-item changed, optional maintenance result).
async fn apply_msg(
    client: &DataClient,
    spec: &mut Option<QuerySpec>,
    cache: &mut HeavyCache,
    msg: WorkerMsg,
) -> (bool, Option<Result<(), String>>) {
    match msg {
        WorkerMsg::Refresh(next) => {
            *spec = Some(next);
            (false, None)
        }
        WorkerMsg::Tick => (false, None),
        WorkerMsg::Mutate(cmd) => {
            match &cmd {
                Command::BackupDatabase(path) => {
                    let err = client.backup_database(path).await;
                    return (
                        false,
                        Some(if err.is_empty() { Ok(()) } else { Err(err) }),
                    );
                }
                Command::ExportCsv(path, from, to) => {
                    let err = client.export_csv(*from, *to, path).await;
                    return (
                        false,
                        Some(if err.is_empty() { Ok(()) } else { Err(err) }),
                    );
                }
                Command::ExportJson(path, from, to) => {
                    let err = client.export_json(*from, *to, path).await;
                    return (
                        false,
                        Some(if err.is_empty() { Ok(()) } else { Err(err) }),
                    );
                }
                Command::ImportJson(path) => {
                    let err = client.import_json(path).await;
                    let result = if err.is_empty() { Ok(()) } else { Err(err) };
                    if result.is_ok() {
                        cache.invalidate_settings();
                        cache.invalidate_data();
                    }
                    return (false, Some(result));
                }
                Command::RestoreDatabase(path, confirmed) => {
                    let err = client.restore_database(path, *confirmed).await;
                    let result = if err.is_empty() { Ok(()) } else { Err(err) };
                    if result.is_ok() {
                        cache.invalidate_settings();
                        cache.invalidate_data();
                    }
                    return (false, Some(result));
                }
                Command::PruneLogs => {
                    client.prune_logs(now_secs()).await;
                    cache.invalidate_settings();
                    cache.invalidate_data();
                    return (false, Some(Ok(())));
                }
                _ => {}
            }
            let login_changed = matches!(&cmd, Command::SetLoginItem(_));
            let settings_changed = cmd.invalidates_settings();
            let data_changed = cmd.invalidates_data();
            cmd.apply(client).await;
            if settings_changed {
                cache.invalidate_settings();
            }
            if data_changed {
                cache.invalidate_data();
            }
            (login_changed, None)
        }
    }
}

// ── Demo snapshot for headless scenes/tests ──────────────────────────────

fn demo_entry(
    id: i64,
    event_type: &str,
    app_name: &str,
    friendly: &str,
    title: &str,
    site: &str,
    category: &str,
    series: &str,
    episode: &str,
    detail: &str,
    start_time: i64,
    duration: Option<i64>,
) -> TimelineRow {
    TimelineRow {
        id,
        event_type: event_type.into(),
        app_name: app_name.into(),
        friendly_name: friendly.into(),
        window_title: title.into(),
        site: site.into(),
        site_friendly: if site.is_empty() { String::new() } else { site.into() },
        category: category.into(),
        series: series.into(),
        episode: episode.into(),
        detail: detail.into(),
        start_time,
        end_time: duration.map(|d| start_time + d),
        duration,
    }
}

/// Deterministic populated snapshot used by `--scene` snapshots and tests.
pub fn demo_snapshot(lang_en: bool, view: View, period: Period, group: GroupBy) -> Snapshot {
    let now = now_secs();
    let today = dates::start_of_day(now);
    let now_dow = dates::dow(now) as usize;
    let first_dow = if lang_en { 2 } else { 0 };
    let days = dates::days_of_week_for(0, first_dow);
    let now_pos = (now_dow + 7 - first_dow as usize) % 7;
    let sel_mid = today;

    let columns: Vec<ColumnData> = match period {
        Period::Day => {
            let base = [
                (1.2 * 3600.0) as i64,
                (2.5 * 3600.0) as i64,
                (0.8 * 3600.0) as i64,
                (3.4 * 3600.0) as i64,
                (1.7 * 3600.0) as i64,
                (2.2 * 3600.0) as i64,
                (0.9 * 3600.0) as i64,
            ];
            (0..7)
                .map(|i| {
                    let mid = days[i];
                    let total = base[i];
                    ColumnData {
                        key: format!("d{mid}"),
                        label: String::new(),
                        sub: day_num(mid).to_string(),
                        title: String::new(),
                        total_secs: total,
                        over_secs: if i == now_pos { 1200 } else { 0 },
                        is_today: i == now_pos,
                        is_selected: i == now_pos,
                    }
                })
                .collect()
        }
        Period::Week => (0..8)
            .map(|i| {
                let offset = 7 - i;
                let wk = dates::days_of_week_for(offset as i64, first_dow);
                ColumnData {
                    key: format!("w{offset}"),
                    label: format!("{}/{}", day_num(wk[0]), month_num(wk[0])),
                    sub: format!("{}/{}", day_num(wk[6]), month_num(wk[6])),
                    title: String::new(),
                    total_secs: ((1.0 + (i as f64) * 0.31) * 3600.0 * 5.0) as i64,
                    over_secs: 0,
                    is_today: offset == 0,
                    is_selected: offset == 0,
                }
            })
            .collect(),
        Period::Month => {
            let cur_m = month_num(now);
            (0..12)
                .map(|m| {
                    ColumnData {
                        key: format!("m{m}"),
                        label: String::new(),
                        sub: String::new(),
                        title: String::new(),
                        total_secs: ((2.0 + ((m * 7) % 9) as f64 * 0.55) * 3600.0 * 4.0) as i64,
                        over_secs: 0,
                        is_today: (m + 1) as u32 == cur_m,
                        is_selected: (m + 1) as u32 == cur_m,
                    }
                })
                .collect()
        }
    };

    let mut overview = ComputedOverview {
        range_label: String::new(),
        card1_label: String::new(),
        card1_total: 105 * 60,
        card1_avg: 78 * 60,
        card1_avg_label: String::new(),
        card2_label: String::new(),
        card2_total: 12 * 3600 + 40 * 60,
        card2_avg: 9 * 3600 + 20 * 60,
        card2_avg_label: String::new(),
        columns,
        avg_line_secs: if period == Period::Month { 9 * 3600 } else { (1.6 * 3600.0) as i64 },
    };

    let mut logs = Vec::new();
    let duration_entries: &[(&str, &str, &str, &str, &str, &str, &str, &str, &str, i64, i64)] = &[
        ("app", "firefox", "Firefox", "Rust async book", "doc.rust-lang.org", "reading", "Rust Book", "Chapter 12", "", 0, 2700),
        ("app", "code", "VS Code", "rasid-rune/src/ui.rs", "", "productivity", "", "", "", 2700, 3600),
        ("site", "youtube", "YouTube", "Rust GPU UI renderer", "youtube.com", "media", "Rune Devlogs", "S02E03", "", 6300, 2100),
        ("app", "spotify", "Spotify", "Focus mix", "", "media", "Focus", "Track 04", "", 8400, 1500),
        ("site", "youtube", "YouTube", "Arabic tech news", "youtube.com", "entertainment", "Tech Daily", "الحلقة 26", "", 9900, 900),
        ("app", "steam", "Steam", "Rocket League", "", "games", "", "", "", 10800, 1800),
        ("app", "firefox", "Firefox", "Rasid dashboard - GitHub", "github.com", "browsing", "", "", "", 12600, 1200),
        ("app", "obsidian", "Obsidian", "Weekly review notes", "", "reading", "", "", "", 13800, 1800),
        ("system", "", "", "", "", "", "", "", "boot", 0, 0),
    ];
    for (idx, &(etype, app, friendly, title, site, cat, series, episode, _detail, offset, dur)) in
        duration_entries.iter().enumerate()
    {
        let start = today + offset;
        let mut row = demo_entry(
            idx as i64 + 1,
            etype,
            app,
            friendly,
            title,
            site,
            cat,
            series,
            episode,
            "boot",
            start,
            if etype == "system" { None } else { Some(dur) },
        );
        if etype == "system" {
            row.detail = "boot".into();
        }
        logs.push(row);
    }

    let content = vec![
        ("reading".to_string(), "Rust Book".to_string(), "Chapter 12".into(), 2700),
        ("reading".to_string(), "Rust Book".to_string(), "Chapter 13".into(), 1500),
        ("reading".to_string(), "Design Notes".to_string(), "".into(), 1800),
        ("watching".to_string(), "Rune Devlogs".to_string(), "S02E03".into(), 2100),
        ("watching".to_string(), "Rune Devlogs".to_string(), "S02E04".into(), 1200),
        ("watching".to_string(), "Tech Daily".to_string(), "الحلقة 26".into(), 900),
        ("listening".to_string(), "Focus".to_string(), "Track 04".into(), 1500),
    ];

    let report = match group {
        GroupBy::Category => vec![
            ("media".into(), 6500),
            ("productivity".into(), 4200),
            ("reading".into(), 3300),
            ("browsing".into(), 2600),
            ("games".into(), 1800),
            ("entertainment".into(), 900),
        ],
        GroupBy::App => vec![
            ("firefox".into(), 7300),
            ("code".into(), 4200),
            ("youtube".into(), 3000),
            ("obsidian".into(), 1800),
            ("steam".into(), 1800),
            ("spotify".into(), 1500),
        ],
        GroupBy::Site => vec![
            ("youtube.com".into(), 4200),
            ("github.com".into(), 1900),
            ("doc.rust-lang.org".into(), 2700),
        ],
        GroupBy::Series => Vec::new(),
    };

    let categories = vec![
        CategoryInfo { id: 1, name: "media".into(), color: "#e94560".into(), is_builtin: 1, is_deletable: 0, sort: 1 },
        CategoryInfo { id: 2, name: "reading".into(), color: "#16a34a".into(), is_builtin: 1, is_deletable: 0, sort: 2 },
        CategoryInfo { id: 3, name: "games".into(), color: "#9333ea".into(), is_builtin: 1, is_deletable: 0, sort: 3 },
        CategoryInfo { id: 4, name: "entertainment".into(), color: "#f59e0b".into(), is_builtin: 1, is_deletable: 0, sort: 4 },
        CategoryInfo { id: 5, name: "productivity".into(), color: "#2563eb".into(), is_builtin: 1, is_deletable: 0, sort: 5 },
        CategoryInfo { id: 6, name: "browsing".into(), color: "#64748b".into(), is_builtin: 1, is_deletable: 0, sort: 6 },
        CategoryInfo { id: 7, name: "other".into(), color: "#8a7f6e".into(), is_builtin: 1, is_deletable: 0, sort: 7 },
        CategoryInfo { id: 8, name: if lang_en { "Coding" } else { "برمجة" }.into(), color: "#8b5cf6".into(), is_builtin: 0, is_deletable: 1, sort: 8 },
    ];
    let members = vec![
        (8, vec![("app".into(), "code".into()), ("site".into(), "github.com".into())]),
        (1, vec![("site".into(), "youtube.com".into()), ("app".into(), "spotify".into())]),
    ];

    logs.sort_by(|a, b| b.start_time.cmp(&a.start_time).then_with(|| b.id.cmp(&a.id)));

    let mut ribbon_map: HashMap<String, i64> = HashMap::new();
    for l in &logs {
        if l.is_system() {
            continue;
        }
        let cat = if l.category.is_empty() { "other".to_string() } else { l.category.clone() };
        *ribbon_map.entry(cat).or_default() += l.duration.unwrap_or(0);
    }
    let mut ribbon: Vec<(String, i64)> = ribbon_map.into_iter().collect();
    overview.card1_total = ribbon.iter().map(|(_, secs)| *secs).sum();
    ribbon.sort_by(|a, b| b.1.cmp(&a.1));

    let mut usage: HashMap<String, i64> = HashMap::new();
    for l in &logs {
        if l.is_system() {
            continue;
        }
        let secs = event_duration(l.start_time, l.duration, now).max(0);
        let cat = if l.category.is_empty() { "other".to_string() } else { l.category.clone() };
        *usage.entry(format!("category:{cat}")).or_default() += secs;
        *usage.entry(format!("app:{}", l.app_name)).or_default() += secs;
        if !l.site.is_empty() {
            *usage.entry(format!("site:{}", l.site.to_lowercase())).or_default() += secs;
        }
    }

    let insight_logs: Vec<InsightLog> = logs
        .iter()
        .map(|l| InsightLog {
            app_name: l.app_name.clone(),
            friendly_name: l.friendly_name.clone(),
            site: l.site.clone(),
            site_friendly: l.site_friendly.clone(),
            category: l.category.clone(),
            event_type: l.event_type.clone(),
            start_time: l.start_time,
            duration: l.duration,
            detail: l.detail.clone(),
        })
        .collect();
    let insights = compute_insights(
        &insight_logs,
        dates::start_of_day(days[0]),
        now,
    );
    let week_start = dates::start_of_day(days[0]);
    let demo_rules = vec![
        LimitRule {
            target: "youtube.com".into(),
            kind: "site".into(),
            minutes: 45,
            start_minute: 0,
            end_minute: 1440,
            days_mask: 127,
            snooze_until: 0,
        },
        LimitRule {
            target: "media".into(),
            kind: "category".into(),
            minutes: 120,
            start_minute: 8 * 60,
            end_minute: 23 * 60,
            days_mask: 127,
            snooze_until: 0,
        },
        LimitRule {
            target: "steam".into(),
            kind: "app".into(),
            minutes: 30,
            start_minute: 0,
            end_minute: 1440,
            days_mask: 127,
            snooze_until: 0,
        },
    ];
    let demo_goals = vec![
        Goal { target: "media".into(), kind: "category".into(), minutes: 600, direction: "max".into() },
        Goal { target: "code".into(), kind: "app".into(), minutes: 120, direction: "min".into() },
    ];
    let demo_goal_progress = compute_goal_progress(&insight_logs, &demo_goals, week_start, now);
    let demo_day_logs: Vec<DayLog> = logs
        .iter()
        .map(|l| DayLog {
            app_name: l.app_name.clone(),
            category: l.category.clone(),
            site: l.site.clone(),
            event_type: l.event_type.clone(),
            start_time: l.start_time,
            duration: l.duration,
        })
        .collect();
    let demo_streaks = limit_streaks(&demo_day_logs, &demo_rules, week_start, now);
    let _ = (view, sel_mid);

    Snapshot {
        now,
        lang_setting: if lang_en { "en".into() } else { "ar".into() },
        theme_setting: "system".into(),
        summary_frequency: "off".into(),
        limits: demo_rules,
        overview: Some(overview),
        report,
        content,
        logs,
        search_results: Vec::new(),
        ribbon,
        usage,
        banners: vec![BannerItem {
            kind: "site".into(),
            target: "youtube.com".into(),
            label: "YouTube".into(),
            minutes: 75.0,
            warning: false,
        }],
        warnings: vec![BannerItem {
            kind: "app".into(),
            target: "steam".into(),
            label: "Steam".into(),
            minutes: 30.0,
            warning: true,
        }],
        goals: demo_goals,
        goal_progress: demo_goal_progress,
        limit_streaks: demo_streaks,
        category_rules: vec![(1, "reading".into(), "title".into(), "rust".into(), 0, 0)],
        idle_threshold_seconds: DEFAULT_IDLE_SECONDS,
        categories,
        members,
        known_apps: vec![
            ("code".into(), "VS Code".into()),
            ("firefox".into(), "Firefox".into()),
            ("obsidian".into(), "Obsidian".into()),
            ("spotify".into(), "Spotify".into()),
            ("steam".into(), "Steam".into()),
        ],
        known_sites: vec![
            ("github.com".into(), "GitHub".into()),
            ("youtube.com".into(), "YouTube".into()),
            ("doc.rust-lang.org".into(), "Rust Docs".into()),
        ],
        ignored: vec![("site".into(), "intranet.local".into())],
        archived: vec![("app".into(), "slack".into())],
        name_overrides: vec![("code".into(), "VS Code".into())],
        site_overrides: vec![("github.com".into(), "GitHub".into())],
        login_item_enabled: false,
        login_item_supported: true,
        insights: Some(insights),
        insight_rows: Arc::new(Vec::new()),
        focus_until: 0,
        focus_minutes: DEFAULT_FOCUS_MINUTES,
        storage_error: None,
        maintenance_error: None,
        week_start,
        review_note: if lang_en {
            "Balanced week — more reading, less evening scrolling.".into()
        } else {
            "أسبوع متوازن — قراءة أكثر وتصفح مسائي أقل.".into()
        },
        retention_months: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use rasid_core::db::Db;

    #[test]
    fn saved_preferences_are_available_before_first_frame() {
        let path = std::env::temp_dir().join(format!("rasid-rune-prefs-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        assert_eq!(saved_preferences(&path), (None, None));
        {
            let db = Db::open(&path);
            db.set_setting("lang", "ar");
            db.set_setting("theme", "dark");
        }
        assert_eq!(
            saved_preferences(&path),
            (Some("ar".into()), Some("dark".into()))
        );
        {
            let db = Db::open(&path);
            db.set_setting("theme", "");
        }
        let (lang, theme) = saved_preferences(&path);
        assert_eq!(lang.as_deref(), Some("ar"));
        assert_eq!(theme, None);
        {
            let db = Db::open(&path);
            db.set_setting("theme", "contrast");
        }
        assert_eq!(saved_preferences(&path).1.as_deref(), Some("contrast"));
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn language_setting_round_trips_and_populates_snapshot() {
        let path = std::env::temp_dir().join(format!("rasid-rune-lang-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let client = DataClient::local(Arc::new(Db::open(&path)));

        Command::SetLang("en".into()).apply(&client).await;
        assert_eq!(client.get_setting("lang").await, "en");

        let spec = QuerySpec {
            period: Period::Day,
            selected_day: 0,
            week_offset: 0,
            group: GroupBy::Category,
            query: String::new(),
            settings_open: false,
            analysis_open: false,
            insights_open: false,
            first_dow: 0,
        };
        let snap = fetch_snapshot(&client, &spec, &mut HeavyCache::default()).await;
        assert_eq!(snap.lang_setting, "en");
    }

    #[tokio::test]
    async fn settings_data_loads_only_for_settings_view_and_reloads_after_invalidation() {
        let path = std::env::temp_dir().join(format!("rasid-rune-cache-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let client = DataClient::local(Arc::new(Db::open(&path)));
        let mut spec = QuerySpec {
            period: Period::Day,
            selected_day: 0,
            week_offset: 0,
            group: GroupBy::Category,
            query: String::new(),
            settings_open: false,
            analysis_open: false,
            insights_open: false,
            first_dow: 0,
        };
        let mut cache = HeavyCache::default();
        let snap = fetch_snapshot(&client, &spec, &mut cache).await;
        assert!(!cache.settings_loaded);
        assert!(snap.members.is_empty());

        spec.settings_open = true;
        let snap = fetch_snapshot(&client, &spec, &mut cache).await;
        assert!(cache.settings_loaded);
        assert!(!cache.settings_stale);
        assert_eq!(snap.members.len(), snap.categories.len());

        cache.invalidate_settings();
        assert!(cache.settings_stale);
        spec.settings_open = false;
        let _ = fetch_snapshot(&client, &spec, &mut cache).await;
        assert!(cache.settings_was_open == false);
        spec.settings_open = true;
        let _ = fetch_snapshot(&client, &spec, &mut cache).await;
        assert!(!cache.settings_stale);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn member_mutation_refreshes_settings_snapshot() {
        let path = std::env::temp_dir().join(format!("rasid-rune-members-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let client = DataClient::local(Arc::new(Db::open(&path)));
        let spec = QuerySpec {
            period: Period::Day,
            selected_day: 0,
            week_offset: 0,
            group: GroupBy::Category,
            query: String::new(),
            settings_open: true,
            analysis_open: false,
            insights_open: false,
            first_dow: 0,
        };
        let mut cache = HeavyCache::default();
        let snap = fetch_snapshot(&client, &spec, &mut cache).await;
        let cat_id = snap.categories[0].id;
        assert!(!snap
            .members
            .iter()
            .find(|(cid, _)| *cid == cat_id)
            .is_some_and(|(_, m)| m.contains(&("app".into(), "testapp".into()))));

        Command::AddMember(cat_id, "app".into(), "testapp".into())
            .apply(&client)
            .await;
        cache.invalidate_settings();
        let snap = fetch_snapshot(&client, &spec, &mut cache).await;
        assert!(snap
            .members
            .iter()
            .find(|(cid, _)| *cid == cat_id)
            .is_some_and(|(_, m)| m.contains(&("app".into(), "testapp".into()))));

        Command::DeleteMember("app".into(), "testapp".into())
            .apply(&client)
            .await;
        cache.invalidate_settings();
        let snap = fetch_snapshot(&client, &spec, &mut cache).await;
        assert!(snap
            .members
            .iter()
            .find(|(cid, _)| *cid == cat_id)
            .is_some_and(|(_, m)| !m.contains(&("app".into(), "testapp".into()))));
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn weekly_snapshot_loads_the_selected_week() {
        let path = std::env::temp_dir().join(format!("rasid-rune-week-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = Arc::new(Db::open(&path));
        let client = DataClient::local(db.clone());
        let event = rasid_core::db::LogEvent {
            event_type: "app",
            category: "productivity",
            media_kind: "",
            friendly: "Editor",
            site: "",
            site_friendly: "",
            series: "",
            episode: "",
            app: "editor",
            title: "main.rs",
        };
        let prev_week = dates::days_of_week(1);
        db.insert_log(&event, prev_week[0] + 100).expect("insert log");
        db.close_dangling(prev_week[0] + 400);
        let today = dates::start_of_day(now_secs());
        db.insert_log(&event, today + 100).expect("insert log");
        db.close_dangling(today + 300);

        let spec = QuerySpec {
            period: Period::Week,
            selected_day: prev_week[0],
            week_offset: 1,
            group: GroupBy::Category,
            query: String::new(),
            settings_open: false,
            analysis_open: true,
            insights_open: false,
            first_dow: 0,
        };
        let snap = fetch_snapshot(&client, &spec, &mut HeavyCache::default()).await;
        assert_eq!(snap.overview.as_ref().map(|o| o.card1_total), Some(300));
        assert_eq!(snap.logs.len(), 1);
        assert_eq!(snap.logs[0].start_time, prev_week[0] + 100);
        assert_eq!(snap.ribbon, vec![("productivity".to_string(), 300)]);
        assert_eq!(snap.report, vec![("productivity".to_string(), 300)]);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn analysis_data_loads_only_when_analysis_is_open() {
        let path = std::env::temp_dir().join(format!("rasid-rune-analysis-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = Arc::new(Db::open(&path));
        let client = DataClient::local(db.clone());
        let today = dates::start_of_day(now_secs());
        let event = rasid_core::db::LogEvent {
            event_type: "app",
            category: "productivity",
            media_kind: "",
            friendly: "Editor",
            site: "",
            site_friendly: "",
            series: "",
            episode: "",
            app: "editor",
            title: "main.rs",
        };
        db.insert_log(&event, today + 100).expect("insert log");
        db.close_dangling(today + 200);

        let mut spec = QuerySpec {
            period: Period::Day,
            selected_day: 0,
            week_offset: 0,
            group: GroupBy::Category,
            query: String::new(),
            settings_open: false,
            analysis_open: false,
            insights_open: false,
            first_dow: 0,
        };
        let mut cache = HeavyCache::default();
        let snap = fetch_snapshot(&client, &spec, &mut cache).await;
        assert!(snap.report.is_empty());

        spec.analysis_open = true;
        let snap = fetch_snapshot(&client, &spec, &mut cache).await;
        assert_eq!(snap.report, vec![("productivity".to_string(), 100)]);

        db.insert_log(&event, today + 300).expect("insert log");
        db.close_dangling(today + 400);
        spec.analysis_open = false;
        let snap = fetch_snapshot(&client, &spec, &mut cache).await;
        assert_eq!(snap.report, vec![("productivity".to_string(), 100)]);

        spec.analysis_open = true;
        let snap = fetch_snapshot(&client, &spec, &mut cache).await;
        assert_eq!(snap.report, vec![("productivity".to_string(), 200)]);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn limits_follow_today_not_the_selected_day() {
        let path = std::env::temp_dir().join(format!("rasid-rune-limits-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = Arc::new(Db::open(&path));
        let client = DataClient::local(db.clone());
        let today = dates::start_of_day(now_secs());
        let yesterday = today - 86400;
        let event = rasid_core::db::LogEvent {
            event_type: "app",
            category: "productivity",
            media_kind: "",
            friendly: "Editor",
            site: "",
            site_friendly: "",
            series: "",
            episode: "",
            app: "editor",
            title: "main.rs",
        };
        db.insert_log(&event, yesterday + 100).expect("insert log");
        db.close_dangling(yesterday + 100 + 7200);
        Command::SetLimit("editor".into(), "app".into(), 60).apply(&client).await;
        let spec = QuerySpec {
            period: Period::Day,
            selected_day: yesterday,
            week_offset: 0,
            group: GroupBy::Category,
            query: String::new(),
            settings_open: false,
            analysis_open: false,
            insights_open: false,
            first_dow: 0,
        };
        let snap = fetch_snapshot(&client, &spec, &mut HeavyCache::default()).await;
        assert!(snap.banners.is_empty());

        db.insert_log(&event, today + 100).expect("insert log");
        db.close_dangling(today + 100 + 7200);
        let snap = fetch_snapshot(&client, &spec, &mut HeavyCache::default()).await;
        assert!(snap.banners.iter().any(|b| b.kind == "app" && b.target == "editor"));
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn current_year_overview_tracks_today_without_refetching_year() {
        let path = std::env::temp_dir().join(format!("rasid-rune-year-live-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = Arc::new(Db::open(&path));
        let client = DataClient::local(db.clone());
        let today = dates::start_of_day(now_secs());
        let spec = QuerySpec {
            period: Period::Day,
            selected_day: 0,
            week_offset: 0,
            group: GroupBy::Category,
            query: String::new(),
            settings_open: false,
            analysis_open: false,
            insights_open: false,
            first_dow: 0,
        };
        let mut cache = HeavyCache::default();
        let first = fetch_snapshot(&client, &spec, &mut cache).await;
        let today_col = |s: &Snapshot| -> i64 {
            s.overview
                .as_ref()
                .unwrap()
                .columns
                .iter()
                .find(|c| c.is_today)
                .map(|c| c.total_secs)
                .unwrap_or(-1)
        };
        let before = today_col(&first);
        let event = rasid_core::db::LogEvent {
            event_type: "app",
            category: "productivity",
            media_kind: "",
            friendly: "Editor",
            site: "",
            site_friendly: "",
            series: "",
            episode: "",
            app: "editor",
            title: "main.rs",
        };
        db.insert_log(&event, today + 100).expect("insert log");
        db.close_dangling(today + 400);
        let second = fetch_snapshot(&client, &spec, &mut cache).await;
        assert!(cache.year_loaded, "year cache must not refetch on every poll");
        assert_eq!(today_col(&second), before + 300);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn current_year_cache_preserves_pre_midnight_part_of_cross_midnight_session() {
        let path = std::env::temp_dir().join(format!("rasid-rune-year-cross-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = Arc::new(Db::open(&path));
        let client = DataClient::local(db.clone());
        let today = dates::start_of_day(now_secs());
        let event = rasid_core::db::LogEvent {
            event_type: "app",
            category: "productivity",
            media_kind: "",
            friendly: "Editor",
            site: "",
            site_friendly: "",
            series: "",
            episode: "",
            app: "editor",
            title: "main.rs",
        };
        let id = db.insert_log(&event, today - 3600).expect("insert log");
        db.close_log(id, today + 3600);
        let spec = QuerySpec {
            period: Period::Month,
            selected_day: 0,
            week_offset: 0,
            group: GroupBy::Category,
            query: String::new(),
            settings_open: false,
            analysis_open: false,
            insights_open: false,
            first_dow: 0,
        };
        let mut cache = HeavyCache::default();
        let snap = fetch_snapshot(&client, &spec, &mut cache).await;
        let pre_midnight = if dates::year_range(today - 3600).0 == dates::year_range(today).0 { 3600 } else { 0 };
        let overview = snap.overview.as_ref().unwrap();
        assert_eq!(overview.card2_total, 3600 + pre_midnight,
            "year total keeps both halves of a cross-midnight session");
        assert!(cache.year.iter().any(|l| l.start_time >= today && l.duration == Some(3600)),
            "today's live slice is present");
        if pre_midnight > 0 {
            assert!(cache.year.iter().any(|l| l.start_time < today && l.duration == Some(3600)),
                "cached year retains the clipped pre-midnight segment");
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn limit_notifications_are_localized_and_throttled() {
        let banners = vec![BannerItem {
            kind: "site".into(),
            target: "youtube.com".into(),
            label: "YouTube".into(),
            minutes: 75.0,
            warning: false,
        }];
        let mut last = HashMap::new();
        let now = 1_000_000i64;
        let first = due_limit_notifications(&banners, Lang::En, &mut last, now);
        assert_eq!(first.len(), 1);
        assert!(first[0].1.contains("YouTube"));
        assert!(first[0].1.contains("75"));
        assert!(due_limit_notifications(&banners, Lang::En, &mut last, now + 5 * 60_000).is_empty());
        assert!(due_limit_notifications(&banners, Lang::En, &mut last, now + 10 * 60_000).is_empty());
        assert_eq!(
            due_limit_notifications(&banners, Lang::En, &mut last, now + 10 * 60_000 + 1).len(),
            1
        );

        let category = vec![BannerItem {
            kind: "category".into(),
            target: "media".into(),
            label: "media".into(),
            minutes: 120.0,
            warning: false,
        }];
        let mut last_ar = HashMap::new();
        let msg = due_limit_notifications(&category, Lang::Ar, &mut last_ar, now);
        assert_eq!(msg.len(), 1);
        assert!(msg[0].1.contains("وسائط"));
        assert!(msg[0].1.contains("120"));
    }

    #[test]
    fn focus_expiry_and_minutes_validation() {
        assert!(focus_expired(100, 100));
        assert!(focus_expired(100, 150));
        assert!(!focus_expired(0, 150));
        assert!(!focus_expired(200, 150));
        assert_eq!(parse_focus_minutes(None), DEFAULT_FOCUS_MINUTES);
        assert_eq!(parse_focus_minutes(Some("10")), DEFAULT_FOCUS_MINUTES);
        assert_eq!(parse_focus_minutes(Some("999")), DEFAULT_FOCUS_MINUTES);
        assert_eq!(parse_focus_minutes(Some("60")), 60);
    }

    #[tokio::test]
    async fn focus_settings_populate_snapshot() {
        let path = std::env::temp_dir().join(format!("rasid-rune-focus-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let client = DataClient::local(Arc::new(Db::open(&path)));
        Command::SetFocusMinutes(60).apply(&client).await;
        Command::SetFocusUntil(123456).apply(&client).await;
        let spec = QuerySpec {
            period: Period::Day,
            selected_day: 0,
            week_offset: 0,
            group: GroupBy::Category,
            query: String::new(),
            settings_open: false,
            analysis_open: false,
            insights_open: false,
            first_dow: 0,
        };
        let snap = fetch_snapshot(&client, &spec, &mut HeavyCache::default()).await;
        assert_eq!(snap.focus_minutes, 60);
        assert_eq!(snap.focus_until, 123456);
        Command::SetFocusMinutes(999).apply(&client).await;
        let snap = fetch_snapshot(&client, &spec, &mut HeavyCache::default()).await;
        assert_eq!(snap.focus_minutes, DEFAULT_FOCUS_MINUTES);
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn schedules_warnings_snooze_and_goals_populate_snapshot() {
        let path = std::env::temp_dir().join(format!("rasid-rune-phase2-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = Arc::new(Db::open(&path));
        let client = DataClient::local(db.clone());
        let today = dates::start_of_day(now_secs());
        let event = rasid_core::db::LogEvent {
            event_type: "app",
            category: "productivity",
            media_kind: "",
            friendly: "Editor",
            site: "",
            site_friendly: "",
            series: "",
            episode: "",
            app: "editor",
            title: "main.rs",
        };
        db.insert_log(&event, today + 10).expect("insert log");
        db.close_dangling(today + 3010); // 50 minutes

        Command::SetLimitSchedule("editor".into(), "app".into(), 60, 0, 1440, 127)
            .apply(&client)
            .await;
        Command::SetGoal("editor".into(), "app".into(), 600, "max".into())
            .apply(&client)
            .await;
        let mut spec = QuerySpec {
            period: Period::Day,
            selected_day: 0,
            week_offset: 0,
            group: GroupBy::Category,
            query: String::new(),
            settings_open: true,
            analysis_open: false,
            insights_open: true,
            first_dow: 0,
        };
        let mut cache = HeavyCache::default();
        let snap = fetch_snapshot(&client, &spec, &mut cache).await;
        assert_eq!(snap.limits[0].minutes, 60);
        assert_eq!(snap.limits[0].days_mask, 127);
        assert_eq!(snap.goals.len(), 1);
        assert_eq!(snap.goals[0].target, "editor");
        assert!(snap.banners.is_empty());
        assert_eq!(snap.warnings.len(), 1);
        assert!(snap.warnings[0].warning);
        assert!(snap.warnings[0].key().starts_with("warn:"));
        assert_eq!(snap.goal_progress.len(), 1);
        assert!(snap.goal_progress[0].met);
        assert_eq!(snap.limit_streaks.len(), 1);
        assert_eq!(snap.limit_streaks[0].streak, 1);

        // Over the limit: exceeded banner replaces the warning.
        Command::SetLimitSchedule("editor".into(), "app".into(), 45, 0, 1440, 127)
            .apply(&client)
            .await;
        cache.invalidate_data();
        let snap = fetch_snapshot(&client, &spec, &mut cache).await;
        assert_eq!(snap.banners.len(), 1);
        assert!(snap.warnings.is_empty());

        // Snoozing hides the exceeded banner (and would hide warnings too).
        let until = now_secs() + 3600;
        Command::SetLimitSnooze("editor".into(), until).apply(&client).await;
        cache.invalidate_data();
        let snap = fetch_snapshot(&client, &spec, &mut cache).await;
        assert!(snap.banners.is_empty());
        assert!(snap.limits[0].is_snoozed(now_secs()));

        // Goals persist across fetches and category cleanup is handled in Db.
        spec.insights_open = false;
        let snap = fetch_snapshot(&client, &spec, &mut cache).await;
        assert_eq!(snap.goals.len(), 1);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn warning_notification_copy_is_localized_and_distinct() {
        let warnings = vec![BannerItem {
            kind: "category".into(),
            target: "media".into(),
            label: "media".into(),
            minutes: 96.0,
            warning: true,
        }];
        let mut last_warned = HashMap::new();
        let now = 2_000_000i64;
        let first = due_limit_notifications(&warnings, Lang::En, &mut last_warned, now);
        assert_eq!(first.len(), 1);
        assert!(first[0].0.starts_with("warn:category:media"));
        assert!(first[0].1.contains("Approaching") && first[0].1.contains("96"));
        let ar = due_limit_notifications(&warnings, Lang::Ar, &mut HashMap::new(), now);
        assert!(ar[0].1.contains("اقتربت") && ar[0].1.contains("وسائط"));
        assert!(due_limit_notifications(&warnings, Lang::En, &mut last_warned, now + 60_000).is_empty());
    }

    #[tokio::test]
    async fn review_note_retention_and_storage_error_populate_snapshot() {
        let path = std::env::temp_dir().join(format!("rasid-rune-phase3-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = Arc::new(Db::open(&path));
        let week_start = dates::start_of_day(dates::days_of_week(0)[0]);
        db.set_setting(&format!("review_note:{week_start}"), "weekly note");
        db.set_setting("retention_months", "6");
        let client = DataClient::local(db);
        let spec = QuerySpec {
            period: Period::Day,
            selected_day: 0,
            week_offset: 0,
            group: GroupBy::Category,
            query: String::new(),
            settings_open: true,
            analysis_open: false,
            insights_open: true,
            first_dow: 0,
        };
        let snap = fetch_snapshot(&client, &spec, &mut HeavyCache::default()).await;
        assert_eq!(snap.week_start, week_start);
        assert_eq!(snap.review_note, "weekly note");
        assert_eq!(snap.retention_months, 6);
        assert!(snap.storage_error.is_none());
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn summary_frequency_and_limit_snooze_reset_work() {
        let path = std::env::temp_dir().join(format!("rasid-rune-summary-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = Arc::new(Db::open(&path));
        let client = DataClient::local(db.clone());
        let spec = QuerySpec {
            period: Period::Day,
            selected_day: 0,
            week_offset: 0,
            group: GroupBy::Category,
            query: String::new(),
            settings_open: false,
            analysis_open: false,
            insights_open: false,
            first_dow: 0,
        };
        let mut cache = HeavyCache::default();
        Command::SetLimit("editor".into(), "app".into(), 30).apply(&client).await;
        Command::SetLimitSnooze("editor".into(), now_secs() + 3600).apply(&client).await;
        Command::SetSummaryFrequency("daily".into()).apply(&client).await;
        let snap = fetch_snapshot(&client, &spec, &mut cache).await;
        assert_eq!(snap.summary_frequency, "daily");
        assert!(snap.limits.iter().any(|r| r.snooze_until > 0));
        Command::ResetLimitSnoozes.apply(&client).await;
        let snap = fetch_snapshot(&client, &spec, &mut cache).await;
        assert!(snap.limits.iter().all(|r| r.snooze_until == 0));
        Command::SetSummaryFrequency("bogus".into()).apply(&client).await;
        let snap = fetch_snapshot(&client, &spec, &mut cache).await;
        assert_eq!(snap.summary_frequency, "off");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn search_typing_refreshes_are_debounced_but_clearing_is_immediate() {
        let mut spec = Some(QuerySpec {
            period: Period::Day,
            selected_day: 0,
            week_offset: 0,
            group: GroupBy::Category,
            query: String::new(),
            settings_open: false,
            analysis_open: false,
            insights_open: false,
            first_dow: 0,
        });
        let mut next = spec.clone().unwrap();
        next.query = "you".into();
        assert!(is_typing_refresh(&spec, &WorkerMsg::Refresh(next.clone())));
        spec = Some(next);
        let mut next2 = spec.clone().unwrap();
        next2.query = "youtube".into();
        assert!(is_typing_refresh(&spec, &WorkerMsg::Refresh(next2)));
        let mut clear = spec.clone().unwrap();
        clear.query = String::new();
        assert!(!is_typing_refresh(&spec, &WorkerMsg::Refresh(clear)));
        assert!(!is_typing_refresh(&spec, &WorkerMsg::Tick));
    }

    #[tokio::test]
    async fn startup_snapshot_fetch_on_100k_rows_under_budget() {
        use std::time::Instant;
        let path = std::env::temp_dir().join(format!("rasid-rune-bench-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = Arc::new(Db::open(&path));
        {
            let conn = rusqlite::Connection::open(&path).expect("bench seed connection");
            conn.execute_batch("BEGIN").unwrap();
            let now = now_secs();
            let base = now - 100_000 * 300 + 60;
            {
                let mut stmt = conn
                    .prepare(
                        "INSERT INTO activity_logs(event_type,app_name,window_title,start_time,end_time,duration,friendly_name,category,site,site_friendly) \
                         VALUES('app',?1,?2,?3,?4,60,?1,'productivity','', '')",
                    )
                    .unwrap();
                for i in 0..100_000i64 {
                    let start = base + i * 300;
                    stmt.execute(rusqlite::params![
                        format!("app{}", i % 40),
                        format!("window {i}"),
                        start,
                        start + 60
                    ])
                    .unwrap();
                }
            }
            conn.execute_batch("COMMIT").unwrap();
        }
        let client = DataClient::local(db);
        let spec = QuerySpec {
            period: Period::Day,
            selected_day: 0,
            week_offset: 0,
            group: GroupBy::Category,
            query: String::new(),
            settings_open: false,
            analysis_open: false,
            insights_open: false,
            first_dow: 0,
        };
        let mut cache = HeavyCache::default();
        let started = Instant::now();
        let snap = fetch_snapshot(&client, &spec, &mut cache).await;
        let elapsed = started.elapsed();
        eprintln!("startup snapshot fetch on 100k rows: {:?}", elapsed);
        assert!(snap.overview.is_some());
        assert!(!snap.logs.is_empty());
        if !cfg!(debug_assertions) {
            assert!(
                elapsed < std::time::Duration::from_millis(200),
                "startup snapshot fetch took {elapsed:?} (budget 200ms)"
            );
        }
        let _ = std::fs::remove_file(&path);
    }

    #[tokio::test]
    async fn insights_data_loads_only_when_insights_open() {
        let path = std::env::temp_dir().join(format!("rasid-rune-insights-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = Arc::new(Db::open(&path));
        let client = DataClient::local(db.clone());
        let event = rasid_core::db::LogEvent {
            event_type: "app",
            category: "productivity",
            media_kind: "",
            friendly: "Editor",
            site: "",
            site_friendly: "",
            series: "",
            episode: "",
            app: "editor",
            title: "main.rs",
        };
        let today = dates::start_of_day(now_secs());
        let prev_week = dates::days_of_week(1);
        db.insert_log(&event, prev_week[0] + 100).expect("insert log");
        db.close_dangling(prev_week[0] + 400);
        db.insert_log(&event, today + 100).expect("insert log");
        db.close_dangling(today + 400);
        let mut spec = QuerySpec {
            period: Period::Day,
            selected_day: 0,
            week_offset: 0,
            group: GroupBy::Category,
            query: String::new(),
            settings_open: false,
            analysis_open: false,
            insights_open: false,
            first_dow: 0,
        };
        let mut cache = HeavyCache::default();
        let snap = fetch_snapshot(&client, &spec, &mut cache).await;
        assert!(snap.insights.is_none());

        spec.insights_open = true;
        let snap = fetch_snapshot(&client, &spec, &mut cache).await;
        let cur = dates::days_of_week(0);
        let prev = dates::days_of_week(1);
        let (insights_from, _) = dates::day_range(prev[0]);
        let (_, insights_to) = dates::day_range(cur[6]);
        let got = snap.insights.clone().expect("insights loaded");
        assert_eq!(got.week_total, 300);
        assert_eq!(got.prev_week_total, 300);
        assert_eq!(got.top_app, Some(("Editor".into(), 300)));

        // A new log increments the DB revision without a manual cache invalidation,
        // so the 5s poll refreshes Insights instead of serving stale 14-day data.
        db.insert_log(&event, today + 500).expect("insert log");
        db.close_dangling(today + 700);
        let snap = fetch_snapshot(&client, &spec, &mut cache).await;
        let got = snap.insights.expect("insights refreshed");
        assert_eq!(got.week_total, 500);

        assert!(cache.needs_insights_refetch(insights_from, insights_to, cache.insights_revision + 1));
        assert!(!cache.needs_insights_refetch(insights_from, insights_to, cache.insights_revision));
        assert!(cache.needs_insights_refetch(insights_from + 1, insights_to, cache.insights_revision));
        let _ = std::fs::remove_file(&path);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn preferred_daemon_binary_uses_existing_override_then_sibling() {
        let dir = std::env::temp_dir().join(format!(
            "rasid-rune-daemon-bin-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("bundle")).unwrap();
        let stable = dir.join("stable-daemon");
        let sibling = dir.join("bundle/rasid-daemon");
        std::fs::write(&stable, "").unwrap();
        std::fs::write(&sibling, "").unwrap();
        assert_eq!(
            preferred_daemon_binary(Some(stable.clone()), Some(dir.join("bundle/rasid-rune"))),
            stable
        );
        assert_eq!(
            preferred_daemon_binary(
                Some(dir.join("missing")),
                Some(dir.join("bundle/rasid-rune"))
            ),
            sibling
        );
        assert_eq!(
            preferred_daemon_binary(None, None),
            PathBuf::from("rasid-daemon")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn mutations_invalidate_only_affected_caches() {
        let path = std::env::temp_dir().join(format!("rasid-rune-scope-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let client = DataClient::local(Arc::new(Db::open(&path)));
        let mut spec = Some(QuerySpec {
            period: Period::Day,
            selected_day: 0,
            week_offset: 0,
            group: GroupBy::Category,
            query: String::new(),
            settings_open: true,
            analysis_open: false,
            insights_open: false,
            first_dow: 0,
        });
        let mut cache = HeavyCache::default();
        let _ = fetch_snapshot(&client, spec.as_ref().unwrap(), &mut cache).await;
        assert!(cache.year_loaded && cache.settings_loaded && !cache.settings_stale);

        // Preference and limit commands leave both heavy caches intact.
        for cmd in [
            Command::SetSummaryFrequency("daily".into()),
            Command::SetLang("en".into()),
            Command::SetLimit("editor".into(), "app".into(), 30),
            Command::SetLimitSnooze("editor".into(), now_secs() + 60),
        ] {
            apply_msg(&client, &mut spec, &mut cache, WorkerMsg::Mutate(cmd)).await;
            assert!(cache.year_loaded, "logs cache must survive preference/limit command");
            assert!(!cache.settings_stale, "settings cache must survive preference/limit command");
        }

        // Ignore only changes settings-side lists.
        apply_msg(
            &client,
            &mut spec,
            &mut cache,
            WorkerMsg::Mutate(Command::Ignore("app".into(), "editor".into())),
        )
        .await;
        assert!(cache.settings_stale);
        assert!(cache.year_loaded);

        let snap = fetch_snapshot(&client, spec.as_ref().unwrap(), &mut cache).await;
        assert!(!cache.settings_stale);
        let cat_id = snap.categories[0].id;

        // Overrides and members change activity rows and settings caches.
        apply_msg(
            &client,
            &mut spec,
            &mut cache,
            WorkerMsg::Mutate(Command::RenameApp("editor".into(), "Editor Renamed".into())),
        )
        .await;
        assert!(cache.settings_stale && !cache.year_loaded);

        let _ = fetch_snapshot(&client, spec.as_ref().unwrap(), &mut cache).await;
        apply_msg(
            &client,
            &mut spec,
            &mut cache,
            WorkerMsg::Mutate(Command::AddMember(cat_id, "app".into(), "testapp".into())),
        )
        .await;
        assert!(cache.settings_stale && !cache.year_loaded);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn demo_snapshot_ring_total_matches_card_total() {
        let snap = demo_snapshot(false, View::Overview, Period::Day, GroupBy::Category);
        let ov = snap.overview.as_ref().expect("demo overview");
        let ribbon_total: i64 = snap.ribbon.iter().map(|(_, secs)| *secs).sum();
        assert_eq!(ov.card1_total, ribbon_total);
    }

}
