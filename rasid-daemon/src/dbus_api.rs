use crate::backends::{new_active_cache, ActiveCache};
use std::sync::{Arc, Mutex};
use rasid_core::db::{Db, LogEntry};
use zbus::{interface, object_server::SignalContext, ConnectionBuilder};

type Row = (i64, String, String, String, i64, i64, i64, String, String, String, String, String, String, String);

fn to_row(e: &LogEntry) -> Row {
    (e.id, e.event_type.clone(), e.app_name.clone(), e.window_title.clone(),
     e.start_time, e.end_time.unwrap_or(-1), e.duration.unwrap_or(-1),
     e.friendly_name.clone(), e.site.clone(), e.site_friendly.clone(), e.category.clone(),
     e.series.clone(), e.episode.clone(), e.detail.clone())
}

#[derive(Clone)]
pub struct ActivityTracker {
    db: Arc<Db>,
    conn: Arc<Mutex<Option<zbus::Connection>>>,
    runtime: tokio::runtime::Handle,
}

impl ActivityTracker {
    pub fn new(db: Arc<Db>) -> Self {
        ActivityTracker {
            db,
            conn: Arc::new(Mutex::new(None)),
            runtime: tokio::runtime::Handle::current(),
        }
    }

    pub fn set_connection(&self, conn: zbus::Connection) {
        *self.conn.lock().unwrap() = Some(conn);
    }

    fn blocking<F, R>(&self, f: F) -> tokio::task::JoinHandle<R>
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        self.runtime.spawn_blocking(f)
    }

    pub async fn emit_window_changed(&self, app_name: &str, window_title: &str, since: i64) -> zbus::Result<()> {
        let Some(conn) = self.conn.lock().unwrap().clone() else { return Ok(()) };
        let ctxt = SignalContext::new(&conn, "/com/saqr/rasid")?;
        self.window_changed(&ctxt, app_name, window_title, since).await
    }
}

#[interface(name = "com.saqr.rasid")]
impl ActivityTracker {
    async fn ping(&self) -> bool { true }

    async fn get_storage_error(&self) -> String {
        self.db.storage_error().unwrap_or_default()
    }

    async fn backup_database(&self, to_path: &str) -> String {
        let db = self.db.clone();
        let to_path = to_path.to_string();
        self.blocking(move || db.backup_to(&to_path).err().unwrap_or_default())
            .await
            .unwrap_or_else(|e| format!("backup task failed: {e}"))
    }

    async fn export_csv(&self, from: i64, to: i64, path: &str) -> String {
        let db = self.db.clone();
        let path = path.to_string();
        self.blocking(move || db.export_csv(from, to, &path).err().unwrap_or_default())
            .await
            .unwrap_or_else(|e| format!("export task failed: {e}"))
    }

    async fn export_json(&self, from: i64, to: i64, path: &str) -> String {
        let db = self.db.clone();
        let path = path.to_string();
        self.blocking(move || db.export_json(from, to, &path).err().unwrap_or_default())
            .await
            .unwrap_or_else(|e| format!("export task failed: {e}"))
    }

    async fn import_json(&self, path: &str) -> String {
        let db = self.db.clone();
        let path = path.to_string();
        self.blocking(move || db.import_json(&path).err().unwrap_or_default())
            .await
            .unwrap_or_else(|e| format!("import task failed: {e}"))
    }

    async fn restore_database(&self, from_path: &str, confirmed: bool) -> String {
        let db = self.db.clone();
        let from_path = from_path.to_string();
        self.blocking(move || db.restore_from(&from_path, confirmed).err().unwrap_or_default())
            .await
            .unwrap_or_else(|e| format!("restore task failed: {e}"))
    }

    async fn prune_logs(&self, now: i64) -> u32 {
        let db = self.db.clone();
        self.blocking(move || db.prune_logs(now) as u32).await.unwrap_or(0)
    }

    async fn get_status(&self) -> (bool, i64, String, String) {
        let db = self.db.clone();
        self.blocking(move || {
            let (since, app, title) = db.get_status();
            (since > 0, since, app, title)
        })
        .await
        .unwrap_or_else(|_| (false, 0, String::new(), String::new()))
    }

    async fn get_activity_revision(&self) -> i64 {
        let db = self.db.clone();
        self.blocking(move || db.activity_revision()).await.unwrap_or(0)
    }

    async fn get_summary_logs(&self, from: i64, to: i64) -> Vec<(String, String, String, String, i64, i64)> {
        let db = self.db.clone();
        self.blocking(move || {
            db.get_summary_logs(from, to)
                .into_iter()
                .map(|l| (l.event_type, l.app_name, l.category, l.site, l.start_time, l.duration.unwrap_or(-1)))
                .collect()
        })
        .await
        .unwrap_or_default()
    }

    async fn get_timeline(&self, from: i64, to: i64) -> Vec<Row> {
        let db = self.db.clone();
        self.blocking(move || db.get_timeline(from, to).iter().map(to_row).collect())
            .await
            .unwrap_or_default()
    }

    async fn search(&self, query: &str) -> Vec<Row> {
        let db = self.db.clone();
        let query = query.to_string();
        self.blocking(move || db.search(&query).iter().map(to_row).collect())
            .await
            .unwrap_or_default()
    }

    async fn get_report(&self, from: i64, to: i64, group_by: &str) -> Vec<(String, i64)> {
        let db = self.db.clone();
        let group_by = group_by.to_string();
        self.blocking(move || db.get_report(from, to, &group_by))
            .await
            .unwrap_or_default()
    }

    async fn get_series(&self, from: i64, to: i64) -> Vec<(String, String, i64)> {
        let db = self.db.clone();
        self.blocking(move || db.get_series(from, to)).await.unwrap_or_default()
    }

    async fn get_content(&self, from: i64, to: i64) -> Vec<(String, String, String, i64)> {
        let db = self.db.clone();
        self.blocking(move || db.get_content(from, to)).await.unwrap_or_default()
    }

    async fn get_limits(&self) -> Vec<(String, String, i64)> {
        self.db.get_limits()
    }

    async fn set_limit(&self, target: &str, kind: &str, minutes: i64) {
        self.db.set_limit(target, kind, minutes);
    }

    async fn remove_limit(&self, target: &str) {
        self.db.remove_limit(target);
    }

    async fn reset_limit_snoozes(&self) {
        self.db.reset_limit_snoozes();
    }

    async fn get_limit_schedules(&self) -> Vec<(String, String, i64, i64, i64, i64, i64)> {
        self.db.get_limit_schedules()
    }

    async fn set_limit_schedule(&self, target: &str, kind: &str, minutes: i64, start_minute: i64, end_minute: i64, days_mask: i64) {
        self.db.set_limit_schedule(target, kind, minutes, start_minute, end_minute, days_mask);
    }

    async fn set_limit_snooze(&self, target: &str, until: i64) {
        self.db.set_limit_snooze(target, until);
    }

    async fn get_category_rules(&self) -> Vec<(i64, String, String, String, i64, i64)> {
        let db = self.db.clone();
        self.blocking(move || db.get_category_rules()).await.unwrap_or_default()
    }

    async fn set_category_rule(
        &self,
        category: &str,
        field: &str,
        pattern: &str,
        is_regex: i64,
        priority: i64,
    ) -> i64 {
        self.db
            .set_category_rule(category, field, pattern, is_regex, priority)
    }

    async fn remove_category_rule(&self, id: i64) {
        self.db.remove_category_rule(id);
    }

    async fn get_goals(&self) -> Vec<(String, String, i64, String)> {
        self.db.get_goals()
    }

    async fn set_goal(&self, target: &str, kind: &str, minutes: i64, direction: &str) {
        self.db.set_goal(target, kind, minutes, direction);
    }

    async fn remove_goal(&self, target: &str) {
        self.db.remove_goal(target);
    }

    async fn get_name_overrides(&self) -> Vec<(String, String)> {
        self.db.get_name_overrides()
    }

    async fn set_name_override(&self, app_id: &str, friendly: &str) {
        self.db.set_name_override(app_id, friendly);
    }

    async fn remove_name_override(&self, app_id: &str) {
        self.db.remove_name_override(app_id);
    }

    async fn get_known_apps(&self) -> Vec<(String, String)> {
        let db = self.db.clone();
        self.blocking(move || db.get_known_apps()).await.unwrap_or_default()
    }

    async fn get_known_sites(&self) -> Vec<(String, String)> {
        let db = self.db.clone();
        self.blocking(move || db.get_known_sites()).await.unwrap_or_default()
    }

    async fn get_site_overrides(&self) -> Vec<(String, String)> {
        self.db.get_site_overrides()
    }

    async fn set_site_override(&self, site: String, friendly: String) {
        self.db.set_site_override(&site, &friendly);
    }

    async fn remove_site_override(&self, site: String) {
        self.db.remove_site_override(&site);
    }

    async fn get_series_overrides(&self) -> Vec<(String, String)> {
        self.db.get_series_overrides()
    }

    async fn set_series_override(&self, pattern: String, name: String) {
        self.db.set_series_override(&pattern, &name);
    }

    async fn remove_series_override(&self, pattern: String) {
        self.db.remove_series_override(&pattern);
    }

    async fn rename_series(&self, old: String, new: String) {
        self.db.rename_series(&old, &new);
    }

    async fn clear_series(&self, title: String) {
        self.db.clear_series(&title);
    }

    async fn list_ignored(&self) -> Vec<(String, String)> {
        self.db.list_ignored()
    }

    async fn ignore_target(&self, kind: String, target: String) {
        self.db.ignore_target(&kind, &target);
    }

    async fn unignore_target(&self, kind: String, target: String) {
        self.db.unignore_target(&kind, &target);
    }

    async fn archive_target(&self, kind: String, target: String) {
        self.db.archive_target(&kind, &target);
    }

    async fn unarchive_target(&self, kind: String, target: String) {
        self.db.unarchive_target(&kind, &target);
    }

    async fn list_archived(&self) -> Vec<(String, String)> {
        self.db.list_archived()
    }

    async fn get_setting(&self, key: String) -> zbus::fdo::Result<String> {
        Ok(self.db.get_setting(&key).unwrap_or_default())
    }

    async fn set_setting(&self, key: String, value: String) -> zbus::fdo::Result<()> {
        self.db.set_setting(&key, &value);
        Ok(())
    }

    async fn get_categories(&self) -> zbus::fdo::Result<Vec<(i64, String, String, i64, i64, i64)>> {
        Ok(self.db.categories().iter().map(|c| (c.id, c.name.clone(), c.color.clone(),
            c.is_builtin, c.is_deletable, c.sort)).collect())
    }

    async fn get_category_members(&self, id: i64) -> zbus::fdo::Result<Vec<(String, String)>> {
        Ok(self.db.category_members(id))
    }

    async fn add_category(&self, name: String, color: String) -> zbus::fdo::Result<i64> {
        Ok(self.db.add_category(&name, &color))
    }

    async fn rename_category(&self, id: i64, new_name: String) -> zbus::fdo::Result<()> {
        self.db.rename_category(id, &new_name);
        Ok(())
    }

    async fn set_category_color(&self, id: i64, color: String) -> zbus::fdo::Result<()> {
        self.db.set_category_color(id, &color);
        Ok(())
    }

    async fn add_category_member(&self, id: i64, kind: String, target: String) -> zbus::fdo::Result<()> {
        self.db.add_category_member(id, &kind, &target);
        Ok(())
    }

    async fn delete_category_member(&self, kind: String, target: String) -> zbus::fdo::Result<()> {
        self.db.delete_category_member(&kind, &target);
        Ok(())
    }

    async fn delete_category(&self, id: i64) -> zbus::fdo::Result<bool> {
        Ok(self.db.delete_category(id))
    }

    #[zbus(signal)]
    async fn window_changed(&self, ctxt: &zbus::object_server::SignalContext<'_>, app_name: &str, window_title: &str, since: i64) -> zbus::Result<()>;
}

/// Second D-Bus surface for the KWin script. The KWin script targets the
/// daemon's existing `com.saqr.rasid.Daemon` bus name so it does not collide
/// with the GNOME extension, which owns `com.saqr.rasid.WindowSource`.
#[derive(Clone)]
pub struct WindowSourcePush {
    cache: ActiveCache,
}

#[interface(name = "com.saqr.rasid.WindowSource")]
impl WindowSourcePush {
    async fn push_active(&self, app: String, title: String) {
        *self.cache.lock().unwrap_or_else(|e| e.into_inner()) = (app, title);
    }
}

pub async fn serve(db: Arc<Db>) -> zbus::Result<(zbus::Connection, ActivityTracker, ActiveCache)> {
    let tracker = ActivityTracker::new(db);
    let emitter = tracker.clone();
    let cache = new_active_cache();
    let push = WindowSourcePush { cache: cache.clone() };
    let conn = ConnectionBuilder::session()?
        .name("com.saqr.rasid.Daemon")?
        .name("com.saqr.rasid")?
        .serve_at("/com/saqr/rasid", tracker)?
        .serve_at("/com/saqr/rasid/WindowSource", push)?
        .build()
        .await?;
    emitter.set_connection(conn.clone());
    Ok((conn, emitter, cache))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backends::new_active_cache;

    #[test]
    fn push_active_updates_cache() {
        let cache = new_active_cache();
        let push = WindowSourcePush { cache: cache.clone() };
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(push.push_active(
                "org.kde.dolphin".to_string(),
                "Home".to_string(),
            ));
        assert_eq!(
            *cache.lock().unwrap(),
            ("org.kde.dolphin".to_string(), "Home".to_string())
        );
    }

    #[test]
    fn blocking_helper_runs_on_captured_runtime_handle() {
        let path = std::env::temp_dir().join(format!(
            "rasid-dbus-handle-{}.db",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let tracker = rt.block_on(async { ActivityTracker::new(Arc::new(Db::open(&path))) });
        let handle = std::thread::spawn(move || tracker.blocking(|| 7))
            .join()
            .unwrap();
        assert_eq!(rt.block_on(handle).unwrap(), 7);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("db-wal"));
        let _ = std::fs::remove_file(path.with_extension("db-shm"));
    }
}
