//! Rasid's native Rune frontend: rose palette, Arabic-first RTL, daemon data with
//! local SQLite fallback.

pub mod data;
pub mod dbus_client;
pub mod i18n;
pub mod logic;
pub mod theme;
pub mod updater;
#[cfg(target_os = "linux")]
mod linux_setup;
mod tray;
mod ui;
#[cfg(target_os = "windows")]
mod win_platform;
#[cfg(target_os = "macos")]
mod mac_window;
#[cfg(target_os = "macos")]
mod mac_platform;

use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

use rune::{App, AppSpec, Image, ImageCache, Key, KeyEvent, TextEdit, Tx, Waker};
use tokio::sync::mpsc::UnboundedSender;

use crate::data::{BannerItem, Command, QuerySpec, Snapshot, WorkerMsg};
use crate::dbus_client::CategoryInfo;
use crate::i18n::Lang;
use crate::logic::dates;
use crate::logic::goals::Goal;
use crate::logic::limits::{normalize_target, LimitRule};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    #[default]
    Overview,
    Insights,
    Analysis,
    Timeline,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Period {
    #[default]
    Day,
    Week,
    Month,
}

impl Period {
    pub fn key(self) -> &'static str {
        match self {
            Period::Day => "day",
            Period::Week => "week",
            Period::Month => "month",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GroupBy {
    #[default]
    Category,
    App,
    Site,
    Series,
}

impl GroupBy {
    pub fn key(self) -> &'static str {
        match self {
            GroupBy::Category => "category",
            GroupBy::App => "app",
            GroupBy::Site => "site",
            GroupBy::Series => "series",
        }
    }

    pub fn id(self) -> &'static str {
        self.key()
    }

    pub fn tab_label_key(self) -> &'static str {
        match self {
            GroupBy::Category => "analysis.tab.category",
            GroupBy::App => "analysis.tab.app",
            GroupBy::Site => "analysis.tab.site",
            GroupBy::Series => "analysis.tab.content",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ListsTab {
    #[default]
    Apps,
    Sites,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    General,
    Data,
    Goals,
    Categories,
    Lists,
}

pub const APP_ID: &str = "com.saqr.rasid";
pub const LOGO_SIZE: f32 = 46.0;

const LOGO_SVG: &[u8] = include_bytes!("../assets/logo.svg");

pub struct State {
    pub view: View,
    pub period: Period,
    pub selected_day: i64,
    pub week_offset: i64,
    pub group: GroupBy,
    pub searched: TextEdit,
    pub snapshot: Snapshot,
    pub loading: bool,
    pub lang_setting: String,
    pub theme_setting: String,
    pub expanded_id: Option<i64>,
    pub dismissed_banners: HashSet<String>,
    pub worker_tx: Option<UnboundedSender<WorkerMsg>>,
    pub update: Option<updater::UpdateInfo>,
    pub updating: bool,
    pub update_checking: bool,
    pub update_up_to_date: bool,
    pub update_error: Option<String>,
    pub update_tx: Option<std::sync::mpsc::Sender<updater::UpdateRequest>>,
    pub logo_cache: Option<ImageCache>,
    pub logo_image: Option<Image>,
    // Settings form state.
    pub settings_tab: SettingsTab,
    pub pending_confirm: Option<String>,
    pub lists_tab: ListsTab,
    pub settings_search: TextEdit,
    pub add_cat_name: TextEdit,
    pub add_cat_color: TextEdit,
    pub cat_edits: HashMap<String, TextEdit>,
    pub member_edits: HashMap<String, TextEdit>,
    pub member_site: HashSet<String>,
    pub open_members: Option<i64>,
    pub row_edits: HashMap<String, TextEdit>,
    pub archived_open: bool,
    pub goal_target: TextEdit,
    pub goal_minutes: TextEdit,
    pub goal_kind: String,
    pub goal_direction: String,
    pub rule_category: TextEdit,
    pub rule_pattern: TextEdit,
    pub rule_priority: TextEdit,
    pub rule_field: String,
    pub rule_regex: bool,
    pub review_note_edit: TextEdit,
    pub review_note_loaded: String,
    pub backup_path: TextEdit,
    pub export_path: TextEdit,
    pub json_path: TextEdit,
    pub export_from: TextEdit,
    pub export_to: TextEdit,
    pub restore_path: TextEdit,
    pub restore_confirming: bool,
    pub settings_notice: Option<(String, bool)>,
    // Analysis content tree state.
    pub collapsed_series: HashSet<String>,
    pub editing_series: Option<String>,
    pub series_edit: TextEdit,
}

impl Default for State {
    fn default() -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        Self {
            view: View::Overview,
            period: Period::Day,
            selected_day: dates::start_of_day(now),
            week_offset: 0,
            group: GroupBy::Category,
            searched: TextEdit::default(),
            snapshot: Snapshot::default(),
            loading: true,
            lang_setting: "auto".into(),
            theme_setting: "system".into(),
            expanded_id: None,
            dismissed_banners: HashSet::new(),
            worker_tx: None,
            update: None,
            updating: false,
            update_checking: false,
            update_up_to_date: false,
            update_error: None,
            update_tx: None,
            logo_cache: None,
            logo_image: None,
            settings_tab: SettingsTab::General,
            pending_confirm: None,
            lists_tab: ListsTab::Apps,
            settings_search: TextEdit::default(),
            add_cat_name: TextEdit::default(),
            add_cat_color: TextEdit::default(),
            cat_edits: HashMap::new(),
            member_edits: HashMap::new(),
            member_site: HashSet::new(),
            open_members: None,
            row_edits: HashMap::new(),
            archived_open: false,
            goal_target: TextEdit::default(),
            goal_minutes: TextEdit::default(),
            goal_kind: "category".into(),
            goal_direction: "max".into(),
            rule_category: TextEdit::default(),
            rule_pattern: TextEdit::default(),
            rule_priority: TextEdit::default(),
            rule_field: "title".into(),
            rule_regex: false,
            review_note_edit: TextEdit::default(),
            review_note_loaded: String::new(),
            backup_path: TextEdit::default(),
            export_path: TextEdit::default(),
            json_path: TextEdit::default(),
            export_from: TextEdit::default(),
            export_to: TextEdit::default(),
            restore_path: TextEdit::default(),
            restore_confirming: false,
            settings_notice: None,
            collapsed_series: HashSet::new(),
            editing_series: None,
            series_edit: TextEdit::default(),
        }
    }
}

impl State {
    pub fn lang(&self) -> Lang {
        i18n::resolve_lang(&self.lang_setting)
    }

    pub fn start_update(&mut self) {
        if self.updating {
            return;
        }
        let Some(info) = self.update.clone() else {
            return;
        };
        let Some(tx) = self.update_tx.clone() else {
            self.update_error = Some("updater unavailable".into());
            return;
        };
        self.update_error = None;
        self.updating = true;
        if tx.send(updater::UpdateRequest::Install(info)).is_err() {
            self.updating = false;
            self.update_error = Some("updater unavailable".into());
        }
    }

    pub fn check_update(&mut self) {
        if self.update_checking || self.updating {
            return;
        }
        let Some(tx) = self.update_tx.clone() else {
            self.update_error = Some("updater unavailable".into());
            return;
        };
        self.update_error = None;
        self.update_up_to_date = false;
        self.update_checking = true;
        if tx.send(updater::UpdateRequest::Check).is_err() {
            self.update_checking = false;
            self.update_error = Some("updater unavailable".into());
        }
    }

    pub fn query_spec(&self) -> QuerySpec {
        QuerySpec {
            period: self.period,
            selected_day: self.selected_day,
            week_offset: self.week_offset,
            group: self.group,
            query: if self.view == View::Timeline { self.searched.text.clone() } else { String::new() },
            settings_open: self.view == View::Settings,
            analysis_open: self.view == View::Analysis,
            insights_open: self.view == View::Insights,
            first_dow: crate::i18n::week_start_dow(self.lang()),
        }
    }

    pub fn refresh(&self) {
        if let Some(tx) = &self.worker_tx {
            let _ = tx.send(WorkerMsg::Refresh(self.query_spec()));
        }
    }

    pub fn mutate(&self, cmd: Command) {
        if let Some(tx) = &self.worker_tx {
            let _ = tx.send(WorkerMsg::Mutate(cmd));
        }
    }

    /// Apply worker data; returns true only when the view must redraw.
    pub fn apply_snapshot(&mut self, snap: Snapshot) -> bool {
        let mut changed = self.loading || !self.snapshot.same_visible_data(&snap);
        let old_today = dates::start_of_day(self.snapshot.now);
        let new_today = dates::start_of_day(snap.now);
        let follow_today = self.period == Period::Day
            && self.week_offset == 0
            && self.selected_day == old_today
            && new_today != old_today;
        self.lang_setting = snap.lang_setting.clone();
        self.theme_setting = snap.theme_setting.clone();
        if snap.review_note != self.review_note_loaded {
            self.review_note_loaded = snap.review_note.clone();
            self.review_note_edit.replace_text(&snap.review_note);
        }
        self.snapshot = snap;
        self.loading = false;
        if follow_today {
            self.selected_day = new_today;
            self.refresh();
            changed = true;
        }
        changed
    }

    fn active_alerts(&self, source: &[BannerItem], lang: Lang) -> Vec<(String, BannerItem)> {
        let now = self.snapshot.now.max(now_secs());
        source
            .iter()
            .filter(|b| !self.dismissed_banners.contains(&b.key()))
            .filter(|b| {
                self.limit_rule_for(&b.kind, &b.target)
                    .map(|r| !r.is_snoozed(now))
                    .unwrap_or(true)
            })
            .map(|b| {
                let label = data::banner_message(lang, b);
                (b.key(), BannerItem { label, ..b.clone() })
            })
            .collect()
    }

    pub fn active_banners(&self, lang: Lang) -> Vec<(String, BannerItem)> {
        self.active_alerts(&self.snapshot.banners, lang)
    }

    pub fn active_warnings(&self, lang: Lang) -> Vec<(String, BannerItem)> {
        self.active_alerts(&self.snapshot.warnings, lang)
    }

    pub fn set_login_item(&mut self, enabled: bool) {
        self.snapshot.login_item_enabled = enabled;
        self.mutate(Command::SetLoginItem(enabled));
    }

    pub fn toggle_settings(&mut self) {
        let next = if self.view == View::Settings {
            View::Overview
        } else {
            View::Settings
        };
        self.switch_view(next);
    }

    pub fn switch_view(&mut self, view: View) {
        if self.view == view {
            return;
        }
        let crossed_on_demand = matches!(self.view, View::Settings | View::Analysis | View::Insights)
            || matches!(view, View::Settings | View::Analysis | View::Insights);
        let crossed_active_search = (self.view == View::Timeline || view == View::Timeline)
            && !self.searched.text.trim().is_empty();
        self.view = view;
        self.pending_confirm = None;
        if crossed_on_demand || crossed_active_search {
            self.refresh();
        }
    }

    pub fn select_period(&mut self, period: Period) {
        if self.period != period {
            self.period = period;
            if period == Period::Week {
                let first_dow = crate::i18n::week_start_dow(self.lang()) % 7;
                let pos = ((dates::dow(self.selected_day) + 7 - first_dow) % 7) as usize;
                let days = dates::days_of_week_for(self.week_offset, first_dow);
                if let Some(&day) = days.get(pos) {
                    self.selected_day = day;
                }
            }
            self.refresh();
        }
    }

    pub fn select_day(&mut self, index: usize) {
        let first_dow = crate::i18n::week_start_dow(self.lang()) % 7;
        if let Some(&mid) = dates::days_of_week_for(self.week_offset, first_dow).get(index) {
            self.selected_day = mid;
            self.refresh();
        }
    }

    pub fn select_week(&mut self, offset: i64) {
        let offset = offset.clamp(0, 7);
        let first_dow = crate::i18n::week_start_dow(self.lang()) % 7;
        let pos = ((dates::dow(self.selected_day) + 7 - first_dow) % 7) as usize;
        let Some(&day) = dates::days_of_week_for(offset, first_dow).get(pos) else {
            return;
        };
        if self.week_offset == offset && self.selected_day == day {
            return;
        }
        self.week_offset = offset;
        self.selected_day = day;
        self.refresh();
    }

    pub fn nav_prev(&mut self) {
        match self.period {
            Period::Week => {
                self.select_week(self.week_offset + 1);
                return;
            }
            Period::Day => {
                self.select_week(self.week_offset + 1);
                return;
            }
            Period::Month => {
                self.selected_day = dates::shift_month(self.selected_day, -1);
            }
        }
        self.refresh();
    }

    pub fn nav_next(&mut self) {
        match self.period {
            Period::Week => {
                self.select_week(self.week_offset - 1);
                return;
            }
            Period::Day => {
                self.select_week(self.week_offset - 1);
                return;
            }
            Period::Month => {
                self.selected_day = dates::shift_month(self.selected_day, 1);
            }
        }
        self.refresh();
    }

    pub fn set_group(&mut self, group: GroupBy) {
        if self.group != group {
            self.group = group;
            self.refresh();
        }
    }

    pub fn set_lang(&mut self, value: &str) {
        self.lang_setting = value.to_string();
        self.mutate(Command::SetLang(value.to_string()));
    }

    pub fn set_theme(&mut self, value: &str) {
        self.theme_setting = value.to_string();
        self.mutate(Command::SetTheme(value.to_string()));
    }

    pub fn set_summary_frequency(&mut self, value: &str) {
        let value = data::normalize_summary_frequency(value);
        self.snapshot.summary_frequency = value.clone();
        self.mutate(Command::SetSummaryFrequency(value));
    }

    pub fn reset_limit_snoozes(&mut self) {
        for rule in &mut self.snapshot.limits {
            rule.snooze_until = 0;
        }
        self.dismissed_banners.clear();
        self.mutate(Command::ResetLimitSnoozes);
        self.refresh();
    }

    pub fn toggle_focus(&mut self) {
        if self.snapshot.focus_active() {
            self.snapshot.focus_until = 0;
            self.mutate(Command::SetFocusUntil(0));
        } else {
            let now = now_secs();
            let until = now + self.snapshot.focus_minutes * 60;
            self.snapshot.now = now;
            self.snapshot.focus_until = until;
            self.mutate(Command::SetFocusUntil(until));
        }
    }

    pub fn set_focus_minutes(&mut self, minutes: i64) {
        self.snapshot.focus_minutes = minutes;
        self.mutate(Command::SetFocusMinutes(minutes));
    }

    pub fn dismiss_banners(&mut self) {
        for b in self.snapshot.banners.iter().chain(self.snapshot.warnings.iter()) {
            self.dismissed_banners.insert(b.key());
        }
    }

    pub fn snooze_limit(&mut self, kind: &str, target: &str, minutes: i64) {
        let until = self.snapshot.now.max(now_secs()) + minutes.max(1) * 60;
        let norm = normalize_target(kind, target);
        for r in &mut self.snapshot.limits {
            if r.kind == kind && normalize_target(&r.kind, &r.target) == norm {
                r.snooze_until = until;
            }
        }
        self.mutate(Command::SetLimitSnooze(target.to_string(), until));
    }

    pub fn update_limit_schedule(
        &mut self,
        kind: &str,
        target: &str,
        start_minute: i64,
        end_minute: i64,
        days_mask: i64,
    ) {
        let norm = normalize_target(kind, target);
        let start = start_minute.clamp(0, 1440);
        let end = end_minute.clamp(0, 1440);
        let mask = days_mask.clamp(0, 127);
        let found = self.snapshot.limits.iter_mut().find(|r| {
            r.kind == kind && normalize_target(&r.kind, &r.target) == norm
        });
        let Some(rule) = found else { return };
        rule.start_minute = start;
        rule.end_minute = end;
        rule.days_mask = mask;
        let (target, kind, minutes) = (rule.target.clone(), rule.kind.clone(), rule.minutes);
        self.mutate(Command::SetLimitSchedule(target, kind, minutes, start, end, mask));
    }

    pub fn set_notice(&mut self, key: &str, error: bool) {
        self.settings_notice = Some((key.to_string(), error));
    }

    pub fn clear_notice(&mut self) {
        self.settings_notice = None;
    }

    pub fn add_goal(&mut self) {
        let raw = self.goal_target.text.trim().to_string();
        if raw.is_empty() {
            self.set_notice("settings.goals.errorTarget", true);
            return;
        }
        let Some(minutes) = self.goal_minutes.text.trim().parse::<i64>().ok().filter(|m| *m > 0) else {
            self.set_notice("settings.goals.errorMinutes", true);
            return;
        };
        let target = if self.goal_kind == "site" { raw.to_lowercase() } else { raw };
        let goal = Goal {
            target: target.clone(),
            kind: self.goal_kind.clone(),
            minutes,
            direction: self.goal_direction.clone(),
        };
        let key = goal.key();
        if !self.snapshot.goals.iter().any(|g| g.key() == key) {
            self.snapshot.goals.push(goal);
        }
        self.goal_target.replace_text("");
        self.goal_minutes.replace_text("");
        self.set_notice("settings.goals.saved", false);
        self.mutate(Command::SetGoal(
            target,
            self.goal_kind.clone(),
            minutes,
            self.goal_direction.clone(),
        ));
        self.refresh();
    }

    pub fn remove_goal(&mut self, target: &str) {
        self.snapshot.goals.retain(|g| g.target != target);
        self.snapshot.goal_progress.retain(|g| g.goal.target != target);
        self.mutate(Command::RemoveGoal(target.to_string()));
        self.refresh();
    }

    pub fn add_category_rule(&mut self) {
        let category = self.rule_category.text.trim().to_string();
        let pattern = self.rule_pattern.text.trim().to_string();
        if category.is_empty() || pattern.is_empty() {
            self.set_notice("settings.rules.errorRequired", true);
            return;
        }
        self.clear_notice();
        let priority = self.rule_priority.text.trim().parse::<i64>().unwrap_or(0);
        let is_regex = if self.rule_regex { 1 } else { 0 };
        let id = -(self.snapshot.category_rules.len() as i64) - 1;
        self.snapshot.category_rules.push((
            id,
            category.clone(),
            self.rule_field.clone(),
            pattern.clone(),
            is_regex,
            priority,
        ));
        self.mutate(Command::SetCategoryRule(
            category,
            self.rule_field.clone(),
            pattern,
            is_regex,
            priority,
        ));
        self.rule_pattern.replace_text("");
        self.refresh();
    }

    pub fn remove_category_rule(&mut self, id: i64) {
        self.snapshot.category_rules.retain(|(rid, ..)| *rid != id);
        self.mutate(Command::RemoveCategoryRule(id));
        self.refresh();
    }

    pub fn set_idle_threshold(&mut self, seconds: i64) {
        self.snapshot.idle_threshold_seconds = seconds;
        self.mutate(Command::SetIdleThreshold(seconds));
    }

    pub fn save_review_note(&mut self) {
        let note = self.review_note_edit.text.clone();
        self.review_note_loaded = note.clone();
        self.snapshot.review_note = note.clone();
        self.mutate(Command::SetReviewNote(self.snapshot.week_start, note));
    }

    pub fn backup_database(&mut self) {
        let path = self.backup_path.text.trim().to_string();
        if path.is_empty() {
            self.set_notice("settings.data.error.emptyBackup", true);
            return;
        }
        self.set_notice("settings.data.notice.started", false);
        self.mutate(Command::BackupDatabase(path));
    }

    fn export_range(&self) -> Result<(i64, i64), &'static str> {
        let week = if self.snapshot.week_start > 0 {
            self.snapshot.week_start
        } else {
            dates::start_of_day(now_secs())
        };
        let from_text = self.export_from.text.trim();
        let from = if from_text.is_empty() {
            week
        } else {
            dates::parse_date_bound(from_text, false)
                .ok_or("settings.data.error.invalidDate")?
        };
        let to_text = self.export_to.text.trim();
        let to = if to_text.is_empty() {
            let first_dow = crate::i18n::week_start_dow(self.lang());
            let days = dates::days_of_week_for(0, first_dow);
            dates::day_range(days[6]).1
        } else {
            dates::parse_date_bound(to_text, true)
                .ok_or("settings.data.error.invalidDate")?
        };
        if to < from {
            return Err("settings.data.error.invalidRange");
        }
        Ok((from, to))
    }

    pub fn export_csv(&mut self) {
        let path = self.export_path.text.trim().to_string();
        if path.is_empty() {
            self.set_notice("settings.data.error.emptyExport", true);
            return;
        }
        let (from, to) = match self.export_range() {
            Ok(range) => range,
            Err(key) => {
                self.set_notice(key, true);
                return;
            }
        };
        self.set_notice("settings.data.notice.started", false);
        self.mutate(Command::ExportCsv(path, from, to));
    }

    pub fn export_json(&mut self) {
        let path = self.json_path.text.trim().to_string();
        if path.is_empty() {
            self.set_notice("settings.data.error.emptyJson", true);
            return;
        }
        let (from, to) = match self.export_range() {
            Ok(range) => range,
            Err(key) => {
                self.set_notice(key, true);
                return;
            }
        };
        self.set_notice("settings.data.notice.started", false);
        self.mutate(Command::ExportJson(path, from, to));
    }

    pub fn import_json(&mut self) {
        let path = self.json_path.text.trim().to_string();
        if path.is_empty() {
            self.set_notice("settings.data.error.emptyImport", true);
            return;
        }
        self.set_notice("settings.data.notice.started", false);
        self.mutate(Command::ImportJson(path));
        self.refresh();
    }

    pub fn prepare_restore(&mut self) {
        if self.restore_path.text.trim().is_empty() {
            self.set_notice("settings.data.error.emptyRestore", true);
            return;
        }
        self.clear_notice();
        self.restore_confirming = true;
    }

    pub fn cancel_restore(&mut self) {
        self.restore_confirming = false;
    }

    pub fn confirm_restore(&mut self) {
        if !self.restore_confirming {
            return;
        }
        self.restore_confirming = false;
        let path = self.restore_path.text.trim().to_string();
        if path.is_empty() {
            self.set_notice("settings.data.error.emptyRestore", true);
            return;
        }
        self.set_notice("settings.data.notice.started", false);
        self.mutate(Command::RestoreDatabase(path, true));
        self.refresh();
    }

    pub fn set_retention(&mut self, months: i64) {
        let value = if matches!(months, 3 | 6 | 12) { months } else { 0 };
        self.snapshot.retention_months = value;
        self.mutate(Command::SetRetention(value));
    }

    pub fn prune_logs(&mut self) {
        self.mutate(Command::PruneLogs);
    }

    pub fn category_custom_color(&self, category: &str, dark: bool) -> rune::Color {
        let color = self
            .snapshot
            .categories
            .iter()
            .find(|c| c.name == category)
            .and_then(|c| match theme::builtin_key(&c.name) {
                Some(key) if theme::is_legacy_default(key, &c.color) => None,
                _ => Some(c.color.as_str()),
            });
        theme::category_color(category, dark, color)
    }
}

/// Small helpers exposed to the UI page module.
impl State {
    pub fn category_for_key(&self, key: &str) -> Option<&CategoryInfo> {
        self.snapshot.categories.iter().find(|c| c.name == key)
    }

    pub fn limit_rule_for(&self, kind: &str, target: &str) -> Option<&LimitRule> {
        let norm = normalize_target(kind, target);
        self.snapshot
            .limits
            .iter()
            .find(|r| r.kind == kind && normalize_target(&r.kind, &r.target) == norm)
    }

    pub fn limit_for(&self, kind: &str, target: &str) -> Option<i64> {
        self.limit_rule_for(kind, target).map(|r| r.minutes)
    }

    pub fn row_is_ignored(&self, kind: &str, target: &str) -> bool {
        let target_cmp = if kind == "site" {
            target.to_ascii_lowercase()
        } else {
            target.to_string()
        };
        self.snapshot.ignored.iter().any(|(k, t)| {
            k == kind && (if kind == "site" { t.to_ascii_lowercase() } else { t.clone() }) == target_cmp
        })
    }

    pub fn row_is_archived(&self, kind: &str, target: &str) -> bool {
        self.snapshot
            .archived
            .iter()
            .any(|(k, t)| k == kind && t.eq_ignore_ascii_case(target))
    }
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn page_scroll_key(s: &State) -> Option<&'static str> {
    match s.view {
        View::Overview => Some("overview-main"),
        View::Insights => {
            let empty = s
                .snapshot
                .insights
                .as_ref()
                .is_some_and(|i| i.week_total == 0 && i.prev_week_total == 0);
            Some(if empty {
                "insights-empty-scroll"
            } else {
                "insights-page-scroll"
            })
        }
        View::Analysis => Some("analysis-body"),
        View::Timeline => Some("tl-scroll"),
        View::Settings => Some("settings-body"),
    }
}

fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let handled = match &ev.key {
        Key::Escape if ev.mods.is_empty() && s.view == View::Settings => {
            s.switch_view(View::Overview);
            true
        }
        Key::Text(t) if ev.mods.is_empty() && t.eq_ignore_ascii_case("f") => {
            s.toggle_focus();
            true
        }
        _ if ev.is_command('1') => {
            s.switch_view(View::Overview);
            true
        }
        _ if ev.is_command('2') => {
            s.switch_view(View::Insights);
            true
        }
        _ if ev.is_command('3') => {
            s.switch_view(View::Analysis);
            true
        }
        _ if ev.is_command('4') => {
            s.switch_view(View::Timeline);
            true
        }
        _ if ev.is_command(',') => {
            s.toggle_settings();
            true
        }
        Key::PageUp if ev.mods.is_empty() => {
            if let Some(key) = page_scroll_key(s) {
                tx.scroll_page(key, -1);
                true
            } else {
                false
            }
        }
        Key::PageDown if ev.mods.is_empty() => {
            if let Some(key) = page_scroll_key(s) {
                tx.scroll_page(key, 1);
                true
            } else {
                false
            }
        }
        _ => false,
    };
    if handled {
        tx.instant();
    }
    handled
}

const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/Cairo-Regular.ttf"),
    include_bytes!("../assets/fonts/Cairo-Medium.ttf"),
    include_bytes!("../assets/fonts/Cairo-Bold.ttf"),
    include_bytes!("../assets/fonts/Cairo-Black.ttf"),
];

fn seed_scene(s: &mut State, view: View, period: Period, group: GroupBy, en: bool, theme: &str) {
    let now = now_secs();
    s.view = view;
    s.period = period;
    s.group = group;
    s.selected_day = dates::start_of_day(now);
    s.week_offset = 0;
    s.searched = TextEdit::default();
    s.snapshot = data::demo_snapshot(en, view, period, group);
    s.lang_setting = if en { "en".into() } else { "ar".into() };
    s.theme_setting = theme.into();
    s.loading = false;
    s.expanded_id = None;
    s.dismissed_banners.clear();
    s.editing_series = None;
    s.archived_open = false;
    s.review_note_edit.replace_text(&s.snapshot.review_note);
    s.review_note_loaded = s.snapshot.review_note.clone();
}

fn scene_overview(s: &mut State) {
    seed_scene(s, View::Overview, Period::Day, GroupBy::Category, false, "dark");
}
fn scene_overview_week(s: &mut State) {
    seed_scene(s, View::Overview, Period::Week, GroupBy::Category, false, "dark");
}
fn scene_overview_month(s: &mut State) {
    seed_scene(s, View::Overview, Period::Month, GroupBy::Category, false, "dark");
}
fn scene_insights(s: &mut State) {
    seed_scene(s, View::Insights, Period::Day, GroupBy::Category, false, "dark");
}
fn scene_analysis(s: &mut State) {
    seed_scene(s, View::Analysis, Period::Day, GroupBy::Category, false, "dark");
}
fn scene_analysis_content(s: &mut State) {
    seed_scene(s, View::Analysis, Period::Day, GroupBy::Series, false, "dark");
}
fn scene_timeline(s: &mut State) {
    seed_scene(s, View::Timeline, Period::Day, GroupBy::Category, false, "dark");
}
fn scene_settings(s: &mut State) {
    seed_scene(s, View::Settings, Period::Day, GroupBy::Category, false, "dark");
}
fn scene_settings_data(s: &mut State) {
    scene_settings(s);
    s.settings_tab = SettingsTab::Data;
}
fn scene_settings_goals(s: &mut State) {
    scene_settings(s);
    s.settings_tab = SettingsTab::Goals;
}
fn scene_settings_categories(s: &mut State) {
    scene_settings(s);
    s.settings_tab = SettingsTab::Categories;
}
fn scene_settings_lists(s: &mut State) {
    scene_settings(s);
    s.settings_tab = SettingsTab::Lists;
}
fn scene_english(s: &mut State) {
    seed_scene(s, View::Overview, Period::Week, GroupBy::Category, true, "dark");
}
fn scene_insights_en(s: &mut State) {
    seed_scene(s, View::Insights, Period::Day, GroupBy::Category, true, "dark");
}
fn scene_analysis_en(s: &mut State) {
    seed_scene(s, View::Analysis, Period::Day, GroupBy::Category, true, "dark");
}
fn scene_timeline_en(s: &mut State) {
    seed_scene(s, View::Timeline, Period::Day, GroupBy::Category, true, "dark");
}
fn scene_settings_en(s: &mut State) {
    seed_scene(s, View::Settings, Period::Day, GroupBy::Category, true, "dark");
}
fn scene_dark(s: &mut State) {
    seed_scene(s, View::Overview, Period::Day, GroupBy::Category, false, "dark");
}
fn scene_light(s: &mut State) {
    seed_scene(s, View::Overview, Period::Day, GroupBy::Category, false, "light");
}

fn setup_logo(s: &mut State, waker: Waker) {
    let cache = ImageCache::new(waker);
    let image = cache.svg(LOGO_SVG, LOGO_SIZE, 3.0);
    let _ = image.wait();
    s.logo_image = Some(image);
    s.logo_cache = Some(cache);
}

pub fn app() -> App<State> {
    rune::set_app_id(APP_ID);
    let spec = AppSpec::<State> {
        scenes: &[
            ("overview", scene_overview),
            ("overview-week", scene_overview_week),
            ("overview-month", scene_overview_month),
            ("insights", scene_insights),
            ("analysis", scene_analysis),
            ("analysis-content", scene_analysis_content),
            ("timeline", scene_timeline),
            ("settings", scene_settings),
            ("settings-data", scene_settings_data),
            ("settings-goals", scene_settings_goals),
            ("settings-categories", scene_settings_categories),
            ("settings-lists", scene_settings_lists),
            ("english", scene_english),
            ("en-insights", scene_insights_en),
            ("en-analysis", scene_analysis_en),
            ("en-timeline", scene_timeline_en),
            ("en-settings", scene_settings_en),
            ("dark", scene_dark),
            ("light", scene_light),
        ],
        min_size: Some((1100.0, 720.0)),
        setup: Some(setup_logo),
        fonts: FONTS,
        families: ("Cairo", "ui-monospace"),
        on_key: Some(on_key),
        ..AppSpec::new("راصد", (1400.0, 900.0), State::default, ui::view)
    };
    let app = App::new(spec).strict_keys(true);
    #[cfg(target_os = "linux")]
    let app = app.keep_running().single_instance_dbus(false);
    #[cfg(target_os = "windows")]
    let app = app
        .keep_running()
        .on_power(win_platform::on_power)
        .on_quit(win_platform::on_quit);
    #[cfg(target_os = "macos")]
    let app = app
        .keep_running()
        .on_power(mac_platform::on_power)
        .on_quit(mac_platform::on_quit);
    let handle = app.handle();
    app.init(move || {
        let mut state = State::default();
        let (lang, theme) = data::saved_preferences(&data::local_db_path());
        if let Some(lang) = lang {
            state.lang_setting = lang;
        }
        if let Some(theme) = theme {
            state.theme_setting = theme;
        }
        state.update_error = updater::take_update_error();
        let tx = data::spawn_worker(handle.clone(), state.query_spec());
        state.worker_tx = Some(tx);
        let (update_tx, update_rx) = std::sync::mpsc::channel();
        state.update_tx = Some(update_tx);
        updater::spawn(handle.clone(), update_rx);
        state
    })
}

pub fn run_app() {
    if !rune::single_instance(APP_ID) {
        return;
    }
    rune::set_app_id(APP_ID);
    let _ = rune::set_app_icon(include_bytes!("../assets/icon.png").as_slice());
    let _ = rune_notify::register(&rune_notify::Identity::new(APP_ID, "راصد"));
    #[cfg(target_os = "linux")]
    {
        let _ = linux_setup::ensure_launch_setup();
    }
    #[cfg(target_os = "windows")]
    win_platform::start();
    #[cfg(target_os = "macos")]
    mac_platform::start();
    let app = app();
    let handle = app.handle();
    let _tray = tray::spawn_tray(handle.clone());
    rune_notify::on_click(move |click: rune_notify::Click| {
        if let Some(token) = click.activation_token() {
            handle.activate(token.to_string());
        } else {
            handle.open();
        }
    });
    app.run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    fn press_key(rt: &mut Runtime<State>, key: rune::Key, mods: rune::Mods) {
        rt.key(KeyEvent { key, mods });
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn keyboard_shortcuts_navigate_focus_and_close_settings() {
        let mut state = State::default();
        scene_overview(&mut state);
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.on_key = Some(on_key);
        rt.frame(0.0);
        assert!(rt.find("focus-shortcut").is_some(), "focus chip shows its F hint");

        press_key(&mut rt, rune::Key::Command('2'), rune::Mods::CMD);
        assert_eq!(rt.state.view, View::Insights);
        press_key(&mut rt, rune::Key::Command('3'), rune::Mods::CMD);
        assert_eq!(rt.state.view, View::Analysis);
        press_key(&mut rt, rune::Key::Command('4'), rune::Mods::CMD);
        assert_eq!(rt.state.view, View::Timeline);
        press_key(&mut rt, rune::Key::Command('1'), rune::Mods::CMD);
        assert_eq!(rt.state.view, View::Overview);

        let before = rt.state.snapshot.focus_active();
        press_key(&mut rt, rune::Key::Text("f".into()), rune::Mods::NONE);
        assert_ne!(rt.state.snapshot.focus_active(), before);
        press_key(&mut rt, rune::Key::Text("f".into()), rune::Mods::NONE);
        assert_eq!(rt.state.snapshot.focus_active(), before);

        press_key(&mut rt, rune::Key::Command(','), rune::Mods::CMD);
        assert_eq!(rt.state.view, View::Settings);
        assert!(rt.find("settings-shortcuts").is_some(), "settings list shortcut hints");
        press_key(&mut rt, rune::Key::Escape, rune::Mods::NONE);
        assert_eq!(rt.state.view, View::Overview);

        press_key(&mut rt, rune::Key::Command(','), rune::Mods::CMD);
        assert_eq!(rt.state.view, View::Settings);
        press_key(&mut rt, rune::Key::Command(','), rune::Mods::CMD);
        assert_eq!(rt.state.view, View::Overview);
        assert!(rt.duplicate_keys().is_empty());
    }

    #[test]
    fn scheduled_summary_and_limit_reset_controls_work_in_settings() {
        let mut state = State::default();
        scene_settings(&mut state);
        state.snapshot.limits[0].snooze_until = state.snapshot.now + 3600;
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        click(&mut rt, "summary-daily");
        assert_eq!(rt.state.snapshot.summary_frequency, "daily");
        click(&mut rt, "summary-weekly");
        assert_eq!(rt.state.snapshot.summary_frequency, "weekly");
        click(&mut rt, "summary-off");
        assert_eq!(rt.state.snapshot.summary_frequency, "off");
        click(&mut rt, "reset-limit-snoozes");
        assert!(rt.state.snapshot.limits.iter().all(|r| r.snooze_until == 0));
        assert!(rt.duplicate_keys().is_empty());
    }

    #[test]
    fn high_contrast_theme_can_be_selected_in_settings() {
        let mut state = State::default();
        scene_settings(&mut state);
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        click(&mut rt, "theme-contrast");
        assert_eq!(rt.state.theme_setting, "contrast");
        rt.frame(1.0 / 60.0);
        assert!(rt.duplicate_keys().is_empty());
    }

    #[test]
    fn seeded_scene_has_data_and_banners() {
        let mut s = State::default();
        scene_overview(&mut s);
        assert_eq!(s.view, View::Overview);
        assert_eq!(s.lang(), Lang::Ar);
        assert!(s.snapshot.overview.is_some());
        assert!(!s.active_banners(Lang::Ar).is_empty());
        assert!(!s.snapshot.logs.is_empty());
    }

    #[test]
    fn unchanged_snapshots_skip_redraw_unless_an_event_is_ongoing() {
        let mut s = State::default();
        let snap = data::demo_snapshot(false, View::Overview, Period::Day, GroupBy::Category);
        assert!(s.apply_snapshot(snap.clone()));

        let mut later = snap.clone();
        later.now += 5;
        assert!(!s.apply_snapshot(later));

        let mut changed = snap.clone();
        changed.report[0].1 += 60;
        assert!(s.apply_snapshot(changed));

        let mut ongoing = snap.clone();
        ongoing.logs[0].duration = None;
        ongoing.logs[0].end_time = None;
        assert!(s.apply_snapshot(ongoing.clone()));
        let mut next_tick = ongoing;
        next_tick.now += 5;
        assert!(s.apply_snapshot(next_tick));
    }

    #[test]
    fn insights_view_renders_cards_and_navigation() {
        let mut state = State::default();
        scene_overview(&mut state);
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        click(&mut rt, "nav-insights");
        assert_eq!(rt.state.view, View::Insights);
        for key in [
            "insights-page",
            "insight-total",
            "insight-top-app",
            "insight-top-site",
            "insight-top-category",
            "insight-peak-hour",
            "insight-longest-block",
            "insight-switches",
            "insight-night",
            "insights-goals",
            "insights-streaks",
            "goal-card-category:media",
            "goal-card-app:code",
            "streak-site:youtube.com",
            "insights-review",
            "review-note",
            "review-save",
        ] {
            assert!(rt.find(key).is_some(), "missing insights key {key}");
        }
        assert!(rt.duplicate_keys().is_empty());
        assert!(rt.find("period-day").is_none(), "period pills hidden on insights");
    }

    #[test]
    fn focus_toolbar_and_settings_duration_update_state() {
        let mut state = State::default();
        scene_overview(&mut state);
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        assert!(rt.find("focus-toggle").is_some());
        click(&mut rt, "focus-toggle");
        assert!(rt.state.snapshot.focus_until > rt.state.snapshot.now);
        assert!(rt.state.snapshot.focus_active());
        click(&mut rt, "focus-toggle");
        assert_eq!(rt.state.snapshot.focus_until, 0);

        click(&mut rt, "nav-settings");
        assert!(rt.find("focus-minutes-60").is_some());
        click(&mut rt, "focus-minutes-60");
        assert_eq!(rt.state.snapshot.focus_minutes, 60);
        assert!(rt.duplicate_keys().is_empty());
    }

    #[test]
    fn active_focus_forces_redraw_each_tick() {
        let mut s = State::default();
        let mut snap = data::demo_snapshot(false, View::Overview, Period::Day, GroupBy::Category);
        snap.focus_until = snap.now + 60;
        assert!(s.apply_snapshot(snap.clone()));
        let mut later = snap.clone();
        later.now += 5;
        assert!(s.apply_snapshot(later));
    }

    #[test]
    fn navigation_and_period_changes_update_state() {
        use chrono::TimeZone;
        let mut s = State::default();
        scene_overview(&mut s);
        s.select_period(Period::Week);
        assert_eq!(s.period, Period::Week);
        s.nav_prev();
        assert_eq!(s.week_offset, 1);
        s.nav_next();
        assert_eq!(s.week_offset, 0);
        s.selected_day = chrono::Local.with_ymd_and_hms(2026, 10, 15, 0, 0, 0).unwrap().timestamp();
        let s0 = s.selected_day;
        s.select_period(Period::Month);
        s.nav_prev();
        assert!(s.selected_day < s0);
        s.nav_next();
        assert_eq!(s.selected_day, s0);

        s.searched.replace_text("rust");
        s.switch_view(View::Timeline);
        assert_eq!(s.query_spec().query, "rust");
        s.switch_view(View::Overview);
        assert_eq!(s.query_spec().query, "");
        s.switch_view(View::Insights);
        assert!(s.query_spec().insights_open);
        s.switch_view(View::Analysis);
        assert!(s.query_spec().analysis_open);
        assert!(!s.query_spec().insights_open);
        s.switch_view(View::Settings);
        assert!(!s.query_spec().analysis_open);
        assert!(s.query_spec().settings_open);
    }

    #[test]
    fn midnight_rollover_follows_today_unless_viewing_history() {
        let mut s = State::default();
        s.period = Period::Day;
        s.week_offset = 0;
        let base = data::demo_snapshot(false, View::Overview, Period::Day, GroupBy::Category);
        let today = dates::start_of_day(now_secs());
        s.snapshot = base.clone();
        s.snapshot.now = today + 3600;
        s.selected_day = today;
        let mut next = base;
        let tomorrow = dates::start_of_day(today + 36 * 3600);
        next.now = tomorrow + 60;
        assert!(s.apply_snapshot(next.clone()));
        assert_eq!(s.selected_day, tomorrow, "today follows the new day");
        let _ = s.apply_snapshot(next.clone());
        assert_eq!(s.selected_day, tomorrow);

        let mut history = State::default();
        history.period = Period::Day;
        history.week_offset = 0;
        history.snapshot = s.snapshot.clone();
        history.selected_day = today - 86_400;
        let kept = history.selected_day;
        let _ = history.apply_snapshot(next);
        assert_eq!(history.selected_day, kept, "browsing an old day must not jump");
    }

    #[test]
    fn month_navigation_preserves_day_across_leap_year() {
        use chrono::{Datelike, TimeZone};
        let mut s = State::default();
        s.period = Period::Month;
        s.selected_day = chrono::Local.with_ymd_and_hms(2024, 2, 29, 0, 0, 0).unwrap().timestamp();
        s.nav_prev();
        let dt = chrono::Local.timestamp_opt(s.selected_day, 0).unwrap();
        assert_eq!((dt.year(), dt.month(), dt.day()), (2024, 1, 29));
        s.nav_next();
        let dt = chrono::Local.timestamp_opt(s.selected_day, 0).unwrap();
        assert_eq!((dt.year(), dt.month(), dt.day()), (2024, 2, 29));
        s.selected_day = chrono::Local.with_ymd_and_hms(2024, 1, 31, 0, 0, 0).unwrap().timestamp();
        s.nav_next();
        let dt = chrono::Local.timestamp_opt(s.selected_day, 0).unwrap();
        assert_eq!((dt.month(), dt.day()), (2, 29));
    }

    #[test]
    fn weekly_navigation_selects_weeks_and_keeps_weekday() {
        let mut s = State::default();
        s.period = Period::Week;
        let today = s.selected_day;
        s.nav_prev();
        assert_eq!(s.week_offset, 1);
        assert_eq!(dates::dow(s.selected_day), dates::dow(today));
        assert!(s.selected_day < today);
        s.nav_next();
        assert_eq!(s.week_offset, 0);
        assert_eq!(s.selected_day, today);
        for _ in 0..20 {
            s.nav_prev();
        }
        assert_eq!(s.week_offset, 7);
    }

    #[test]
    fn settings_actions_report_validation_and_submit_valid_requests() {
        let mut s = State::default();
        s.backup_database();
        assert_eq!(s.settings_notice.as_ref().map(|(k, e)| (k.as_str(), *e)),
            Some(("settings.data.error.emptyBackup", true)));
        s.export_csv();
        assert_eq!(s.settings_notice.as_ref().map(|(k, e)| (k.as_str(), *e)),
            Some(("settings.data.error.emptyExport", true)));
        s.import_json();
        assert_eq!(s.settings_notice.as_ref().map(|(k, e)| (k.as_str(), *e)),
            Some(("settings.data.error.emptyImport", true)));
        s.prepare_restore();
        assert_eq!(s.settings_notice.as_ref().map(|(k, e)| (k.as_str(), *e)),
            Some(("settings.data.error.emptyRestore", true)));

        s.add_goal();
        assert_eq!(s.settings_notice.as_ref().map(|(k, e)| (k.as_str(), *e)),
            Some(("settings.goals.errorTarget", true)));
        s.goal_target.replace_text("firefox");
        s.add_goal();
        assert_eq!(s.settings_notice.as_ref().map(|(k, e)| (k.as_str(), *e)),
            Some(("settings.goals.errorMinutes", true)));

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        s.worker_tx = Some(tx);
        s.backup_path.replace_text("/tmp/backup.db");
        s.backup_database();
        assert_eq!(s.settings_notice.as_ref().map(|(_, e)| *e), Some(false));
        assert!(matches!(
            rx.try_recv(),
            Ok(crate::data::WorkerMsg::Mutate(crate::data::Command::BackupDatabase(_)))
        ));
        s.export_path.replace_text("/tmp/export.csv");
        s.export_from.replace_text("2026-12-10");
        s.export_to.replace_text("2026-12-01");
        s.export_csv();
        assert_eq!(s.settings_notice.as_ref().map(|(k, e)| (k.as_str(), *e)),
            Some(("settings.data.error.invalidRange", true)));
        s.export_from.replace_text("not-a-date");
        s.export_csv();
        assert_eq!(s.settings_notice.as_ref().map(|(k, e)| (k.as_str(), *e)),
            Some(("settings.data.error.invalidDate", true)));
        s.export_from.replace_text("2026-12-01");
        s.export_to.replace_text("2026-12-10");
        s.export_csv();
        assert_eq!(s.settings_notice.as_ref().map(|(_, e)| *e), Some(false));
        assert!(matches!(
            rx.try_recv(),
            Ok(crate::data::WorkerMsg::Mutate(crate::data::Command::ExportCsv(_, _, _)))
        ));
    }

    #[test]
    fn day_navigation_moves_selected_day_with_week() {
        let mut s = State::default();
        s.period = Period::Day;
        s.week_offset = 0;
        let today = s.selected_day;
        s.nav_prev();
        assert_eq!(s.week_offset, 1);
        assert_eq!(dates::dow(s.selected_day), dates::dow(today));
        assert_eq!(today - s.selected_day, 7 * 86_400);
        s.nav_next();
        assert_eq!(s.week_offset, 0);
        assert_eq!(s.selected_day, today);
        for _ in 0..20 {
            s.nav_prev();
        }
        assert_eq!(s.week_offset, 7);
    }

    #[test]
    fn week_arrows_and_columns_select_the_week() {
        let mut state = State::default();
        scene_overview_week(&mut state);
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        click(&mut rt, "ov-prev");
        assert_eq!(rt.state.week_offset, 1);
        click(&mut rt, "ov-col-w3");
        assert_eq!(rt.state.week_offset, 3);
        click(&mut rt, "ov-next");
        assert_eq!(rt.state.week_offset, 2);
    }

    #[test]
    fn overview_day_chart_renders_day_columns_once() {
        let mut state = State::default();
        scene_overview(&mut state);
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        let keys: Vec<String> = rt.elements().into_iter().filter_map(|e| e.key).collect();
        let cols = keys.iter().filter(|k| k.starts_with("ov-col-")).count();
        assert_eq!(cols, 7);
        assert!(!keys.iter().any(|k| k.starts_with("ov-rhythm") || k == "ov-gauge-rhythm"));
    }

    #[test]
    fn rtl_header_and_pages_render_unique_keys_in_headless_runtime() {
        let mut state = State::default();
        scene_overview(&mut state);
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        let duplicates = rt.duplicate_keys();
        assert!(duplicates.is_empty(), "duplicate keys: {duplicates:?}");
        let (x, y) = rt.find("period-week").expect("period pill present");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.period, Period::Week);
        let (x, y) = rt.find("nav-settings").expect("gear present");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.view, View::Settings);
    }

    fn click(rt: &mut Runtime<State>, key: &str) {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing key {key}"));
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1.0 / 60.0);
    }

    #[test]
    fn overview_preview_links_open_analysis_and_timeline() {
        let mut state = State::default();
        scene_overview(&mut state);
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        assert!(rt.duplicate_keys().is_empty());
        click(&mut rt, "nav-analysis");
        assert_eq!(rt.state.view, View::Analysis);

        let mut state = State::default();
        scene_overview(&mut state);
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        click(&mut rt, "ov-log-8");
        assert_eq!(rt.state.view, View::Timeline);
        assert_eq!(rt.state.expanded_id, Some(8));
    }

    #[test]
    fn overview_puts_vertical_timeline_left_and_breakdown_below_chart() {
        for scene in [scene_overview as fn(&mut State), scene_english] {
            let mut state = State::default();
            scene(&mut state);
            let mut rt = Runtime::new(
                state,
                ui::view,
                (1400.0, 900.0),
                Env { system_dark: false, scale: 1.0 },
            );
            rt.frame(0.0);
            assert!(rt.duplicate_keys().is_empty());
            let (tx, _) = rt.find("ov-timeline-panel").expect("vertical timeline column");
            let (mx, _) = rt.find("overview-main").expect("main column");
            let (_, cy) = rt.find("overview-card").expect("chart card");
            let (_, gy) = rt.find("overview-gauge").expect("breakdown card");
            assert!(tx < mx, "timeline column should be physically left: timeline={tx} main={mx}");
            assert!(gy > cy, "breakdown should sit below chart: chart={cy} gauge={gy}");
            assert!(rt.find("ov-timeline-scroll").is_some());
            assert!(rt.find("ov-legend-bar-0").is_some(), "breakdown includes share bars");
            assert!(rt.find("ov-legend-pct-0").is_some(), "breakdown includes percentages");
        }
    }

    #[test]
    fn overview_layout_does_not_overlap_at_min_window_size() {
        for scene in [scene_overview as fn(&mut State), scene_english] {
            let mut state = State::default();
            scene(&mut state);
            let mut rt = Runtime::new(
                state,
                ui::view,
                (1100.0, 720.0),
                Env { system_dark: false, scale: 1.0 },
            );
            rt.frame(0.0);
            assert!(rt.duplicate_keys().is_empty());
            let rect = |key: &str| {
                rt.elements()
                    .into_iter()
                    .find(|e| e.key.as_deref() == Some(key))
                    .unwrap_or_else(|| panic!("missing {key}"))
                    .rect
            };
            let card = rect("overview-card");
            let gauge = rect("overview-gauge");
            let main = rect("overview-main");
            let ring = rect("ov-ring");
            let legend = rect("ov-legend");
            assert!(gauge[1] >= card[1] + card[3] - 0.5, "gauge overlaps chart: chart={card:?} gauge={gauge:?}");
            assert!(gauge[0] >= main[0] - 0.5 && gauge[0] + gauge[2] <= main[0] + main[2] + 0.5, "gauge escapes main column");
            for (name, r) in [("ring", ring), ("legend", legend)] {
                assert!(
                    r[0] >= gauge[0] && r[0] + r[2] <= gauge[0] + gauge[2] + 0.5,
                    "{name} escapes gauge horizontally: {r:?} gauge={gauge:?}"
                );
                assert!(
                    r[1] >= gauge[1] && r[1] + r[3] <= gauge[1] + gauge[3] + 0.5,
                    "{name} escapes gauge vertically: {r:?} gauge={gauge:?}"
                );
            }
        }
    }

    #[test]
    fn settings_hides_limit_banners() {
        let mut state = State::default();
        scene_settings(&mut state);
        let mut rt = Runtime::new(
            state,
            ui::view,
            (1400.0, 900.0),
            Env { system_dark: false, scale: 1.0 },
        );
        rt.frame(0.0);
        assert!(rt.find("banner-snooze-site:youtube.com").is_none());
    }

    #[test]
    fn overview_preview_lists_newest_activity_first() {
        let mut state = State::default();
        scene_overview(&mut state);
        let mut rt = Runtime::new(
            state,
            ui::view,
            (1400.0, 900.0),
            Env { system_dark: false, scale: 1.0 },
        );
        rt.frame(0.0);
        let mut rows: Vec<(f32, i64)> = rt
            .elements()
            .into_iter()
            .filter_map(|e| {
                let id = e.key.as_deref()?.strip_prefix("ov-log-")?.parse().ok()?;
                Some((e.rect[1], id))
            })
            .collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        let ids: Vec<i64> = rows.into_iter().map(|(_, id)| id).collect();
        assert!(ids.len() > 5, "more than five events fill the column: {ids:?}");
        assert_eq!(ids.iter().take(6).copied().collect::<Vec<_>>(), vec![8, 7, 6, 5, 4, 3]);
        assert!(rt.find("ov-log-3").is_some(), "sixth event is rendered");
    }

    #[test]
    fn overview_preview_virtualizes_large_logs() {
        let mut state = State::default();
        scene_overview(&mut state);
        let template = state.snapshot.logs[0].clone();
        let base = template.start_time;
        state.snapshot.logs = (0..5000)
            .map(|i| {
                let mut row = template.clone();
                row.id = i + 1;
                row.start_time = base - i * 60;
                row
            })
            .collect();
        let mut rt = Runtime::new(
            state,
            ui::view,
            (1400.0, 900.0),
            Env { system_dark: false, scale: 1.0 },
        );
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.duplicate_keys().is_empty());
        let mounted = rt
            .elements()
            .into_iter()
            .filter(|e| {
                e.key.as_deref().is_some_and(|k| {
                    k.starts_with("ov-log-") && k[7..].bytes().all(|b| b.is_ascii_digit())
                })
            })
            .count();
        assert!(mounted > 5, "visible preview rows fill the column");
        assert!(mounted < 200, "only visible preview rows are mounted, got {mounted}");
        assert!(rt.find("ov-log-1").is_some());
        assert!(rt.find("ov-log-5000").is_none());
    }

    #[test]
    fn insights_use_balanced_cards_and_fill_the_heatmap() {
        let mut state = State::default();
        scene_insights(&mut state);
        let pct_media = state
            .snapshot
            .goal_progress
            .iter()
            .find(|g| g.goal.key() == "category:media")
            .expect("media goal progress")
            .percent;
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        let rect = |key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("missing {key}"))
                .rect
        };
        let cards = [
            "insight-active-days",
            "insight-top-app",
            "insight-top-site",
            "insight-top-category",
            "insight-peak-hour",
            "insight-longest-block",
            "insight-switches",
            "insight-night",
            "insight-away",
        ];
        for key in cards {
            let r = rect(key);
            assert!(r[2] >= 250.0, "{key} should be readable, width={}", r[2]);
        }
        let mut rows: Vec<i32> = cards.iter().map(|k| rect(k)[1].round() as i32).collect();
        rows.sort();
        rows.dedup();
        assert_eq!(rows.len(), 3, "nine cards lay out as three rows");
        assert!(rt.find("heat-axis").is_some(), "heatmap hour axis");
        assert!(rt.find("heat-legend").is_some(), "heatmap legend");
        assert!(rect("heat-0-0")[2] > 24.0, "heatmap cells expand across the row");
        let track = rect("goal-track-category:media");
        let fill = rect("goal-fill-category:media");
        let expected = track[2] * (pct_media as f32 / 100.0);
        assert!((fill[2] - expected).abs() <= 4.0, "goal bar scales with card: fill={} expected={expected}", fill[2]);
    }

    #[test]
    fn insights_cards_show_shares_averages_and_mini_charts() {
        let mut state = State::default();
        scene_insights(&mut state);
        let insights = state.snapshot.insights.clone().expect("insights seeded");
        let mut rt = Runtime::new(
            state,
            ui::view,
            (1400.0, 900.0),
            Env { system_dark: false, scale: 1.0 },
        );
        rt.frame(0.0);
        assert!(rt.duplicate_keys().is_empty());
        let rect = |key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("missing {key}"))
                .rect
        };

        for key in ["insight-delta", "insight-daily-average", "insight-prev-week"] {
            assert!(rt.find(key).is_some(), "hero is missing {key}");
        }
        for key in ["insight-top-app", "insight-top-site", "insight-top-category"] {
            let share = format!("{key}-share");
            let track = format!("{key}-track");
            let fill = format!("{key}-fill");
            assert!(rt.find(&share).is_some(), "missing {share}");
            assert!(
                rect(&fill)[2] <= rect(&track)[2] + 1.0,
                "{fill} should fit inside {track}"
            );
        }
        if insights.top_app.is_some() && insights.week_total > 0 {
            assert!(rect("insight-top-app-fill")[2] > 0.0);
        }

        assert!(rt.find("insight-active-days-dots").is_some());
        assert!(rt.find("insight-peak-bars").is_some());
        assert!(rt.find("insight-peak-bar-0").is_some());
        assert!(rt.find("insight-peak-bar-23").is_some());
        assert!(rt.find("insight-longest-track").is_some());
        assert!(rt.find("insight-longest-fill").is_some());
        assert!(rt.find("insight-night-share").is_some());
        assert!(rt.find("insight-away-share").is_some());
        assert!(rt.find("insight-night-track").is_some());
        assert!(rt.find("insight-night-fill").is_some());

        let compact_y = rect("insight-active-days")[1];
        for key in ["insight-peak-hour", "insight-longest-block", "insight-switches"] {
            assert!(
                (rect(key)[1] - compact_y).abs() < 2.0,
                "{key} should share the compact row"
            );
        }
    }

    #[test]
    fn analysis_uses_summary_and_western_percentages() {
        let mut state = State::default();
        scene_analysis(&mut state);
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        assert!(rt.find("analysis-summary").is_some());
        assert!(rt.find("analysis-total").is_some());
        let value = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref().is_some_and(|k| k.starts_with("report-value-")))
            .expect("report value");
        let text = value.text.unwrap_or_default();
        assert!(text.contains('%'), "percent missing: {text}");
        assert!(
            !text.chars().any(|c| ('\u{0660}'..='\u{0669}').contains(&c)),
            "percent should use Western digits: {text}"
        );
    }

    #[test]
    fn timeline_ribbon_shows_category_share_without_clock_axis() {
        let mut state = State::default();
        scene_timeline(&mut state);
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        assert!(rt.find("timeline-axis").is_none());
        assert!(
            !rt.elements()
                .iter()
                .any(|e| e.key.as_deref().is_some_and(|k| k.starts_with("tl-axis-"))),
            "a category-share bar must not draw a 24-hour clock axis"
        );
        let ribbon = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("tl-ribbon"))
            .expect("ribbon");
        assert_eq!(ribbon.role, "img");
        assert_eq!(ribbon.label.as_deref(), Some("توزيع الفئات"));
    }

    #[test]
    fn insights_virtualizes_large_activity_lists() {
        let mut state = State::default();
        scene_insights(&mut state);
        let template = state.snapshot.logs[0].clone();
        let base = template.start_time;
        state.snapshot.insight_rows = std::sync::Arc::new(
            (0..5000)
                .map(|i| {
                    let mut row = template.clone();
                    row.id = i + 1;
                    row.start_time = base - i * 60;
                    row
                })
                .collect(),
        );
        let mut rt = Runtime::new(
            state,
            ui::view,
            (1400.0, 900.0),
            Env { system_dark: false, scale: 1.0 },
        );
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.duplicate_keys().is_empty());
        let mounted = rt
            .elements()
            .into_iter()
            .filter(|e| {
                e.key.as_deref().is_some_and(|k| {
                    k.starts_with("insight-log-") && k[12..].bytes().all(|b| b.is_ascii_digit())
                })
            })
            .count();
        assert!(mounted > 0, "visible insight rows are mounted");
        assert!(mounted < 200, "only visible insight rows are mounted, got {mounted}");
        assert!(rt.find("insight-log-1").is_some(), "newest insight row is mounted");
        assert!(rt.find("insight-log-5000").is_none(), "far insight row stays virtualized");
        assert!(rt.find("insights-activity").is_some());
    }

    #[test]
    fn timeline_virtualizes_large_logs_and_keeps_rows_expandable() {
        let mut state = State::default();
        scene_timeline(&mut state);
        let template = state.snapshot.logs[0].clone();
        let base = template.start_time;
        state.snapshot.logs = (0..5000)
            .map(|i| {
                let mut row = template.clone();
                row.id = i + 1;
                row.start_time = base - i * 60;
                row
            })
            .collect();
        let mut rt = Runtime::new(
            state,
            ui::view,
            (1400.0, 900.0),
            Env { system_dark: false, scale: 1.0 },
        );
        rt.frame(0.0);
        rt.frame(1.0 / 60.0);
        assert!(rt.duplicate_keys().is_empty());
        let mounted = rt
            .elements()
            .into_iter()
            .filter(|e| {
                e.key.as_deref().is_some_and(|k| {
                    k.starts_with("log-") && k[4..].bytes().all(|b| b.is_ascii_digit())
                })
            })
            .count();
        assert!(mounted > 0, "visible log rows are mounted");
        assert!(mounted < 200, "only the visible window is mounted, got {mounted}");
        assert!(rt.find("log-1").is_some(), "first log row is mounted");
        assert!(rt.find("log-5000").is_none(), "far log row stays virtualized");
        click(&mut rt, "log-1");
        assert_eq!(rt.state.expanded_id, Some(1));
        assert!(rt.duplicate_keys().is_empty());
        click(&mut rt, "log-1");
        assert_eq!(rt.state.expanded_id, None);
        rt.update(|_, tx| tx.scroll_key_to("log-5000", 0.0));
        for _ in 0..30 {
            rt.frame(1.0 / 60.0);
        }
        assert!(rt.find("log-5000").is_some(), "jumping mounts far log rows");
    }

    #[test]
    fn settings_members_language_and_timeline_expansion_work() {
        let mut state = State::default();
        scene_settings(&mut state);
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        click(&mut rt, "settings-tab-categories");
        assert!(rt.find("cat-limit-input-1").is_some());
        assert!(rt.find("cat-limit-save-1").is_some());
        assert!(rt.find("cat-limit-clear-1").is_some());
        rt.update(|_, tx| tx.scroll_key_to("cat-members-1", 0.0));
        rt.frame(1.0 / 60.0);
        click(&mut rt, "cat-members-1");
        assert_eq!(rt.state.open_members, Some(1));
        assert!(rt.duplicate_keys().is_empty());
        click(&mut rt, "settings-tab-general");
        rt.update(|_, tx| tx.scroll_key_to("settings-startup", 0.0));
        rt.frame(1.0 / 60.0);
        click(&mut rt, "settings-startup");
        assert!(rt.state.snapshot.login_item_enabled);
        click(&mut rt, "settings-startup");
        assert!(!rt.state.snapshot.login_item_enabled);
        rt.update(|_, tx| tx.scroll_key_to("lang-en", 0.0));
        rt.frame(1.0 / 60.0);
        click(&mut rt, "lang-en");
        assert_eq!(rt.state.lang_setting, "en");
        assert_eq!(rt.state.lang(), Lang::En);
        rt.frame(1.0 / 60.0);
        assert!(rt.duplicate_keys().is_empty());

        let mut state = State::default();
        scene_timeline(&mut state);
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: true, scale: 1.0 });
        rt.frame(0.0);
        click(&mut rt, "log-1");
        assert_eq!(rt.state.expanded_id, Some(1));
        assert!(rt.duplicate_keys().is_empty());
        click(&mut rt, "log-1");
        assert_eq!(rt.state.expanded_id, None);
    }

    #[test]
    fn settings_schedule_editor_and_goals_editor_work() {
        let mut state = State::default();
        scene_settings(&mut state);
        state.goal_target.replace_text("firefox");
        state.goal_minutes.replace_text("180");
        state.goal_kind = "app".into();
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        for key in ["idle-300", "idle-600", "idle-900"] {
            assert!(rt.find(key).is_some(), "missing general settings key {key}");
        }
        click(&mut rt, "settings-tab-categories");
        for key in [
            "sched-editor-cat-1",
            "sched-save-cat-1",
            "sched-day-cat-1-0",
            "sched-start-cat-1",
            "sched-end-cat-1",
            "settings-rules",
            "rule-category",
            "rule-pattern",
            "rule-priority",
            "rule-field-app",
            "rule-field-site",
            "rule-field-title",
            "rule-regex",
            "rule-add",
            "rule-row-1",
            "rule-remove-1",
        ] {
            assert!(rt.find(key).is_some(), "missing category settings key {key}");
        }
        assert!(rt.duplicate_keys().is_empty());
        let before = rt.state.limit_rule_for("category", "media").unwrap().days_mask;
        rt.update(|_, tx| tx.scroll_key_to("sched-day-cat-1-0", 0.0));
        rt.frame(1.0 / 60.0);
        click(&mut rt, "sched-day-cat-1-0");
        let after = rt.state.limit_rule_for("category", "media").unwrap().days_mask;
        assert_eq!(after, before ^ 1);

        click(&mut rt, "settings-tab-goals");
        for key in [
            "settings-goals",
            "goal-add-target",
            "goal-add-minutes",
            "goal-kind-app",
            "goal-kind-category",
            "goal-kind-site",
            "goal-dir-max",
            "goal-dir-min",
            "goal-add",
            "goal-row-category:media",
            "goal-remove-category:media",
        ] {
            assert!(rt.find(key).is_some(), "missing goal settings key {key}");
        }
        assert!(rt.duplicate_keys().is_empty());
        rt.update(|_, tx| tx.scroll_key_to("goal-add", 0.0));
        rt.frame(1.0 / 60.0);
        click(&mut rt, "goal-add");
        assert!(rt.state.snapshot.goals.iter().any(|g| g.target == "firefox" && g.minutes == 180));
        rt.frame(1.0 / 60.0);
        rt.update(|_, tx| tx.scroll_key_to("goal-remove-app:firefox", 0.0));
        rt.frame(1.0 / 60.0);
        click(&mut rt, "goal-remove-app:firefox");
        assert!(rt.state.snapshot.goals.iter().any(|g| g.target == "firefox"), "first click only asks for confirmation");
        assert!(rt.find("goal-remove-app:firefox-confirm").is_some());
        click(&mut rt, "goal-remove-app:firefox-confirm");
        assert!(!rt.state.snapshot.goals.iter().any(|g| g.target == "firefox"));
    }

    #[test]
    fn settings_tabs_split_sections_and_keep_colors_truthful() {
        let mut state = State::default();
        scene_settings(&mut state);
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        assert!(rt.find("settings-general").is_some());
        for key in ["settings-data", "settings-goals", "settings-categories", "settings-lists"] {
            assert!(rt.find(key).is_none(), "{key} should be on another tab");
        }
        for key in [
            "settings-tab-general",
            "settings-tab-data",
            "settings-tab-goals",
            "settings-tab-categories",
            "settings-tab-lists",
        ] {
            assert!(rt.find(key).is_some(), "missing tab {key}");
        }
        click(&mut rt, "settings-tab-data");
        assert!(rt.find("settings-data").is_some());
        assert!(rt.find("settings-general").is_none());
        for key in ["data-backup-path", "data-export-path", "data-json-path", "data-restore-path"] {
            assert!(rt.find(key).is_some(), "missing data path field {key}");
        }
        click(&mut rt, "settings-tab-lists");
        assert!(rt.find("settings-lists").is_some());
        let label = rt
            .elements()
            .into_iter()
            .filter_map(|e| e.text)
            .find(|t| t.contains("المؤرشفة"))
            .expect("archived toggle text");
        assert!(!label.starts_with("▾▸") && !label.starts_with("▾▾"), "double chevron: {label}");
        click(&mut rt, "archived-toggle");
        let label = rt
            .elements()
            .into_iter()
            .filter_map(|e| e.text)
            .find(|t| t.contains("المؤرشفة"))
            .expect("archived toggle text");
        assert!(!label.starts_with("▾▾"), "double chevron when open: {label}");

        click(&mut rt, "settings-tab-categories");
        let swatch = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("cat-swatch-1")).expect("swatch");
        let color = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("cat-color-1")).expect("color field");
        let hex = color.label.expect("color label");
        assert_eq!(
            swatch.fill,
            crate::theme::parse_hex(&hex).expect("valid effective hex"),
            "settings hex {hex} must match rendered swatch"
        );
        assert!(rt.duplicate_keys().is_empty());
    }

    #[test]
    fn data_fields_keep_visible_labels_after_typing() {
        let mut state = State::default();
        scene_settings(&mut state);
        state.backup_path.replace_text("/tmp/my-backup.db");
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        click(&mut rt, "settings-tab-data");
        for key in [
            "data-backup-path-label",
            "data-export-path-label",
            "data-export-from-label",
            "data-export-to-label",
            "data-json-path-label",
            "data-restore-path-label",
        ] {
            let label = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("missing label {key}"));
            assert!(label.text.as_deref().is_some_and(|t| !t.trim().is_empty()), "{key} is empty");
        }
        assert!(rt.duplicate_keys().is_empty());
    }

    #[test]
    fn data_browse_buttons_open_native_dialogs_and_fill_paths() {
        let mut state = State::default();
        scene_settings(&mut state);
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        click(&mut rt, "settings-tab-data");
        for key in [
            "data-backup-browse",
            "data-export-browse",
            "data-json-browse",
            "data-restore-browse",
        ] {
            assert!(rt.find(key).is_some(), "missing browse control {key}");
        }
        click(&mut rt, "data-backup-browse");
        assert_eq!(
            rt.file_dialog().map(|(kind, _)| kind),
            Some(rune::FileDialogKind::Save)
        );
        rt.resolve_file_dialog(Some(std::path::PathBuf::from("/tmp/picked-backup.db"))).unwrap();
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.backup_path.text, "/tmp/picked-backup.db");

        click(&mut rt, "data-export-browse");
        assert_eq!(
            rt.file_dialog().map(|(kind, _)| kind),
            Some(rune::FileDialogKind::Save)
        );
        rt.resolve_file_dialog(Some(std::path::PathBuf::from("/tmp/picked-export.csv"))).unwrap();
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.export_path.text, "/tmp/picked-export.csv");

        // Cancelling leaves the current path untouched.
        click(&mut rt, "data-json-browse");
        assert_eq!(
            rt.file_dialog().map(|(kind, _)| kind),
            Some(rune::FileDialogKind::Open)
        );
        rt.resolve_file_dialog(None).unwrap();
        rt.frame(1.0 / 60.0);
        assert!(rt.state.json_path.text.is_empty());

        click(&mut rt, "data-json-browse");
        rt.resolve_file_dialog(Some(std::path::PathBuf::from("/tmp/picked.json"))).unwrap();
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.json_path.text, "/tmp/picked.json");

        rt.update(|_, tx| tx.scroll_key_to("data-restore-browse", 0.0));
        rt.frame(1.0 / 60.0);
        click(&mut rt, "data-restore-browse");
        assert_eq!(
            rt.file_dialog().map(|(kind, _)| kind),
            Some(rune::FileDialogKind::Open)
        );
        rt.resolve_file_dialog(Some(std::path::PathBuf::from("/tmp/picked-restore.db"))).unwrap();
        rt.frame(1.0 / 60.0);
        assert_eq!(rt.state.restore_path.text, "/tmp/picked-restore.db");
        assert!(rt.duplicate_keys().is_empty());
    }

    #[test]
    fn destructive_settings_actions_require_confirmation() {
        let mut state = State::default();
        scene_settings(&mut state);
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        click(&mut rt, "settings-tab-categories");
        assert_eq!(rt.state.snapshot.category_rules.len(), 1);
        rt.update(|_, tx| tx.scroll_key_to("rule-remove-1", 0.0));
        rt.frame(1.0 / 60.0);
        click(&mut rt, "rule-remove-1");
        assert_eq!(rt.state.snapshot.category_rules.len(), 1, "rule removal waits for confirmation");
        assert!(rt.find("rule-remove-1-confirm").is_some());
        click(&mut rt, "rule-remove-1-cancel");
        assert!(rt.find("rule-remove-1-confirm").is_none());
        click(&mut rt, "rule-remove-1");
        click(&mut rt, "rule-remove-1-confirm");
        assert!(rt.state.snapshot.category_rules.is_empty());

        click(&mut rt, "settings-tab-data");
        rt.update(|_, tx| tx.scroll_key_to("retention-prune", 0.0));
        rt.frame(1.0 / 60.0);
        click(&mut rt, "retention-prune");
        assert!(rt.find("retention-prune-confirm").is_some(), "prune waits for confirmation");
        click(&mut rt, "retention-prune-cancel");
        assert!(rt.find("retention-prune-confirm").is_none());
        click(&mut rt, "retention-prune");
        click(&mut rt, "retention-prune-confirm");
        assert!(rt.find("retention-prune-confirm").is_none());
        assert!(rt.duplicate_keys().is_empty());
    }

    #[test]
    fn banner_snooze_hides_alert_and_keys_stay_unique() {
        let mut state = State::default();
        scene_overview(&mut state);
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        assert!(!rt.state.active_banners(Lang::Ar).is_empty());
        assert!(!rt.state.active_warnings(Lang::Ar).is_empty());
        assert!(rt.duplicate_keys().is_empty(), "duplicate keys: {:?}", rt.duplicate_keys());
        assert!(rt.find("banner-snooze-site:youtube.com").is_some());
        assert!(rt.find("banner-snooze-warn:app:steam").is_some());
        click(&mut rt, "banner-snooze-site:youtube.com");
        assert!(rt.state.active_banners(Lang::Ar).is_empty());
        click(&mut rt, "banner-snooze-warn:app:steam");
        assert!(rt.state.active_warnings(Lang::Ar).is_empty());
    }

    #[test]
    fn settings_data_section_restore_confirmation_and_retention_work() {
        let mut state = State::default();
        scene_settings(&mut state);
        state.restore_path.replace_text("/tmp/rasid-restore.db");
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        click(&mut rt, "settings-tab-data");
        for key in [
            "settings-data",
            "data-backup-path",
            "data-backup",
            "data-export-path",
            "data-export-from",
            "data-export-to",
            "data-export",
            "data-json-path",
            "data-json-export",
            "data-json-import",
            "data-json-hint",
            "data-restore-path",
            "data-restore",
            "retention-0",
            "retention-3",
            "retention-prune",
        ] {
            assert!(rt.find(key).is_some(), "missing data settings key {key}");
        }
        assert!(rt.duplicate_keys().is_empty());
        rt.update(|_, tx| tx.scroll_key_to("data-restore", 0.0));
        rt.frame(1.0 / 60.0);
        click(&mut rt, "data-restore");
        assert!(rt.state.restore_confirming);
        assert!(rt.find("data-restore-confirm").is_some());
        assert!(rt.find("data-restore-warning").is_some());
        click(&mut rt, "data-restore-cancel");
        assert!(!rt.state.restore_confirming);
        click(&mut rt, "data-restore");
        click(&mut rt, "data-restore-confirm");
        assert!(!rt.state.restore_confirming);
        assert_eq!(rt.state.snapshot.retention_months, 0);
        rt.update(|_, tx| tx.scroll_key_to("retention-3", 0.0));
        rt.frame(1.0 / 60.0);
        click(&mut rt, "retention-3");
        assert_eq!(rt.state.snapshot.retention_months, 3);
        assert!(rt.duplicate_keys().is_empty());
    }

    #[test]
    fn settings_layout_keeps_sidebar_and_content_separated_at_min_size() {
        let mut state = State::default();
        scene_settings(&mut state);
        let mut rt = Runtime::new(state, ui::view, (1100.0, 720.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        let rect = |rt: &Runtime<State>, key: &str| {
            rt.elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("missing {key}"))
                .rect
        };
        let nav = rect(&rt, "settings-nav");
        let body = rect(&rt, "settings-body");
        assert!(nav[2] >= 180.0, "nav too narrow: {nav:?}");
        assert!(body[0] + body[2] <= nav[0] + 0.5, "nav overlaps body: nav={nav:?} body={body:?}");
        assert!(body[3] > 300.0, "body scroll area collapsed: {body:?}");
        for (tab, panel) in [
            ("general", "settings-general"),
            ("data", "settings-data"),
            ("goals", "settings-goals"),
            ("categories", "settings-categories"),
            ("lists", "settings-lists"),
        ] {
            click(&mut rt, &format!("settings-tab-{tab}"));
            assert!(rt.find(panel).is_some(), "missing {panel}");
            assert!(rt.duplicate_keys().is_empty(), "duplicate keys on {tab}: {:?}", rt.duplicate_keys());
            let nav = rect(&rt, "settings-nav");
            let body = rect(&rt, "settings-body");
            assert!(body[0] + body[2] <= nav[0] + 0.5, "nav overlaps body on {tab}");
        }
    }

    #[test]
    fn storage_error_banner_and_review_note_save_work() {
        let mut state = State::default();
        scene_overview(&mut state);
        state.snapshot.storage_error = Some("disk I/O error".into());
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        assert!(rt.find("storage-error-banner").is_some());
        assert!(rt.duplicate_keys().is_empty());

        let mut state = State::default();
        scene_insights(&mut state);
        state.review_note_edit.replace_text("new weekly note");
        let mut rt = Runtime::new(state, ui::view, (1400.0, 900.0), Env { system_dark: false, scale: 1.0 });
        rt.frame(0.0);
        rt.update(|_, tx| tx.scroll_key_to("review-save", 0.0));
        rt.frame(1.0 / 60.0);
        click(&mut rt, "review-save");
        assert_eq!(rt.state.snapshot.review_note, "new weekly note");
        assert_eq!(rt.state.review_note_loaded, "new weekly note");
    }

    fn test_update_info() -> crate::updater::UpdateInfo {
        crate::updater::UpdateInfo {
            version: "v3".into(),
            asset_name: "rasid-v3-linux-x86_64.tar.gz".into(),
            download_url:
                "https://github.com/Saqr-Sayed/rasid/releases/download/v3/rasid-v3-linux-x86_64.tar.gz"
                    .into(),
            checksum_url:
                "https://github.com/Saqr-Sayed/rasid/releases/download/v3/SHA256SUMS".into(),
            kind: crate::updater::PackageKind::LinuxTar,
        }
    }

    fn element_by_key(rt: &Runtime<State>, key: &str) -> rune::ElementInfo {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing element {key}"))
    }

    #[test]
    fn empty_insights_state_offers_direct_actions() {
        let mut state = State::default();
        scene_insights(&mut state);
        state.snapshot.insights = Some(crate::logic::insights::Insights::default());
        let mut rt = Runtime::new(
            state,
            ui::view,
            (1400.0, 900.0),
            Env { system_dark: false, scale: 1.0 },
        );
        rt.frame(0.0);
        assert!(rt.find("insights-empty-hero").is_some());
        assert!(rt.find("insights-open-settings").is_some());
        rt.click("insights-add-goal");
        assert_eq!(rt.state.view, View::Settings);
        assert_eq!(rt.state.settings_tab, SettingsTab::Goals);
    }

    #[test]
    fn timeline_log_rows_are_keyboard_buttons() {
        let mut state = State::default();
        scene_timeline(&mut state);
        let mut rt = Runtime::new(
            state,
            ui::view,
            (1400.0, 900.0),
            Env { system_dark: false, scale: 1.0 },
        );
        rt.frame(0.0);
        let row = element_by_key(&rt, "log-8");
        assert_eq!(row.role, "button");
        assert!(row.focusable, "timeline row must be focusable");
        let label = row.label.expect("timeline row needs an accessible label");
        assert!(label.contains("Obsidian"), "label should name the app: {label}");
        assert!(
            label.contains("Weekly review notes"),
            "label should include the window title: {label}"
        );
        rt.focus_by_role("button", &label);
        press_key(&mut rt, rune::Key::Enter, rune::Mods::NONE);
        assert_eq!(rt.state.expanded_id, Some(8));
    }

    #[test]
    fn overview_preview_rows_are_keyboard_buttons() {
        let mut state = State::default();
        scene_overview(&mut state);
        let mut rt = Runtime::new(
            state,
            ui::view,
            (1400.0, 900.0),
            Env { system_dark: false, scale: 1.0 },
        );
        rt.frame(0.0);
        let row = element_by_key(&rt, "ov-log-8");
        assert_eq!(row.role, "button");
        assert!(row.focusable, "overview preview row must be focusable");
        let label = row.label.expect("overview preview row needs an accessible label");
        assert!(label.contains("Obsidian"), "label should name the app: {label}");
        rt.focus_by_role("button", &label);
        press_key(&mut rt, rune::Key::Enter, rune::Mods::NONE);
        assert_eq!(rt.state.view, View::Timeline);
        assert_eq!(rt.state.expanded_id, Some(8));
    }

    #[test]
    fn analysis_controls_are_keyboard_operable() {
        let mut state = State::default();
        scene_analysis_content(&mut state);
        let mut rt = Runtime::new(
            state,
            ui::view,
            (1400.0, 900.0),
            Env { system_dark: false, scale: 1.0 },
        );
        rt.frame(0.0);
        let toggle = element_by_key(&rt, "series-toggle-reading-Rust Book");
        assert_eq!(toggle.role, "button");
        assert!(toggle.focusable);
        let toggle_label = toggle.label.expect("series toggle label");
        rt.focus_by_role_in(
            "series-item-reading-Rust Book",
            "button",
            &toggle_label,
        );
        press_key(&mut rt, rune::Key::Enter, rune::Mods::NONE);
        assert!(rt.state.collapsed_series.contains("reading:Rust Book"));

        let mut state = State::default();
        scene_analysis_content(&mut state);
        let mut rt = Runtime::new(
            state,
            ui::view,
            (1400.0, 900.0),
            Env { system_dark: false, scale: 1.0 },
        );
        rt.frame(0.0);
        let series = element_by_key(&rt, "series-name-reading-Rust Book");
        assert_eq!(series.role, "button");
        assert!(series.focusable);
        let name = series.label.expect("series name label");
        assert_eq!(name, "Rust Book");
        rt.focus_by_role("button", &name);
        press_key(&mut rt, rune::Key::Enter, rune::Mods::NONE);
        assert_eq!(rt.state.view, View::Timeline);
        assert_eq!(rt.state.searched.text, "Rust Book");

        let mut state = State::default();
        scene_analysis_content(&mut state);
        let mut rt = Runtime::new(
            state,
            ui::view,
            (1400.0, 900.0),
            Env { system_dark: false, scale: 1.0 },
        );
        rt.frame(0.0);
        let episode = element_by_key(&rt, "episode-reading-Rust Book-Chapter 12");
        assert_eq!(episode.role, "button");
        assert!(episode.focusable);
        let episode_label = episode.label.expect("episode label");
        assert!(episode_label.contains("Chapter 12"), "{episode_label}");
        rt.focus_by_role("button", &episode_label);
        press_key(&mut rt, rune::Key::Enter, rune::Mods::NONE);
        assert_eq!(rt.state.view, View::Timeline);
        assert_eq!(rt.state.searched.text, "Chapter 12");

        let mut state = State::default();
        scene_analysis_content(&mut state);
        state.snapshot.content =
            vec![("reading".into(), String::new(), "Design Notes".into(), 1800)];
        let mut rt = Runtime::new(
            state,
            ui::view,
            (1400.0, 900.0),
            Env { system_dark: false, scale: 1.0 },
        );
        rt.frame(0.0);
        let item = element_by_key(&rt, "item-content-reading-Design Notes");
        assert_eq!(item.role, "button");
        assert!(item.focusable);
        let item_label = item.label.expect("content item label");
        assert!(item_label.contains("Design Notes"), "{item_label}");
        rt.focus_by_role("button", &item_label);
        press_key(&mut rt, rune::Key::Enter, rune::Mods::NONE);
        assert_eq!(rt.state.view, View::Timeline);
        assert_eq!(rt.state.searched.text, "Design Notes");
    }

    #[test]
    fn update_button_hidden_without_update_and_above_settings_when_available() {
        let mut state = State::default();
        scene_overview(&mut state);
        let mut rt = Runtime::new(
            state,
            ui::view,
            (1100.0, 720.0),
            Env { system_dark: false, scale: 1.0 },
        );
        rt.frame(0.0);
        assert!(rt.find("nav-update").is_none());
        assert!(rt.duplicate_keys().is_empty());

        let mut state = State::default();
        scene_overview(&mut state);
        state.update = Some(test_update_info());
        let mut rt = Runtime::new(
            state,
            ui::view,
            (1100.0, 720.0),
            Env { system_dark: false, scale: 1.0 },
        );
        rt.frame(0.0);
        let (_, update_y) = rt.find("nav-update").expect("update button visible");
        let (_, settings_y) = rt.find("nav-settings").expect("settings button visible");
        assert!(update_y < settings_y);
        assert!(rt.duplicate_keys().is_empty());
    }

    #[test]
    fn clicking_update_sends_once_and_clears_error() {
        let mut state = State::default();
        scene_overview(&mut state);
        let info = test_update_info();
        let (tx, rx) = std::sync::mpsc::channel();
        state.update = Some(info.clone());
        state.update_tx = Some(tx);
        state.update_error = Some("old".into());
        let mut rt = Runtime::new(
            state,
            ui::view,
            (1400.0, 900.0),
            Env { system_dark: false, scale: 1.0 },
        );
        rt.frame(0.0);

        click(&mut rt, "nav-update");
        assert!(rt.state.updating);
        assert!(rt.state.update_error.is_none());
        assert_eq!(
            rx.try_recv().unwrap(),
            crate::updater::UpdateRequest::Install(info)
        );

        click(&mut rt, "nav-update");
        assert!(matches!(
            rx.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ));
        assert!(rt.state.updating);
    }

    #[test]
    fn check_update_sends_once_and_resets_feedback() {
        let mut state = State::default();
        let (tx, rx) = std::sync::mpsc::channel();
        state.update_tx = Some(tx);
        state.update_error = Some("old".into());
        state.update_up_to_date = true;
        state.check_update();
        assert!(state.update_checking);
        assert!(state.update_error.is_none());
        assert!(!state.update_up_to_date);
        assert_eq!(rx.try_recv().unwrap(), crate::updater::UpdateRequest::Check);
        state.check_update();
        assert!(state.update_checking);
        assert!(matches!(
            rx.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ));
    }

    #[test]
    fn settings_update_check_button_sends_manual_check() {
        let mut state = State::default();
        scene_settings(&mut state);
        let (tx, rx) = std::sync::mpsc::channel();
        state.update_tx = Some(tx);
        let mut rt = Runtime::new(
            state,
            ui::view,
            (1400.0, 900.0),
            Env { system_dark: false, scale: 1.0 },
        );
        rt.frame(0.0);
        rt.update(|_, tx| tx.scroll_key_to("settings-update-check", 0.0));
        rt.frame(1.0 / 60.0);
        click(&mut rt, "settings-update-check");
        assert!(rt.state.update_checking);
        assert_eq!(rx.try_recv().unwrap(), crate::updater::UpdateRequest::Check);
        assert!(rt.duplicate_keys().is_empty());
    }

    #[test]
    fn update_send_failure_resets_updating_and_reports_error() {
        let mut state = State::default();
        let (tx, rx) = std::sync::mpsc::channel();
        drop(rx);
        state.update = Some(test_update_info());
        state.update_tx = Some(tx);
        state.start_update();
        assert!(!state.updating);
        assert!(state.update_error.is_some());
    }

    #[test]
    fn update_error_banner_renders_detail() {
        let mut state = State::default();
        scene_overview(&mut state);
        state.update_error = Some("disk full".into());
        let mut rt = Runtime::new(
            state,
            ui::view,
            (1400.0, 900.0),
            Env { system_dark: false, scale: 1.0 },
        );
        rt.frame(0.0);
        assert!(rt.find("update-error-banner").is_some());
        assert!(rt.duplicate_keys().is_empty());
        assert!(i18n::tf(
            crate::i18n::Lang::Ar,
            "update.failed",
            &[("detail", "disk full")]
        )
        .contains("disk full"));
    }
}


