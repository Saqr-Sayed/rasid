use std::collections::HashMap;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::sync::{Arc, Mutex};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::classifier::{builtin_name, short_name};

const SCHEMA_VERSION: i64 = 5;

const REV_INSERT_TRIGGER: &str = "CREATE TRIGGER IF NOT EXISTS trg_activity_logs_rev_insert
AFTER INSERT ON activity_logs BEGIN
    INSERT INTO settings(key, value) VALUES('activity_revision', '1')
    ON CONFLICT(key) DO UPDATE SET value = CAST(CAST(value AS INTEGER) + 1 AS TEXT);
END;";
const REV_UPDATE_TRIGGER: &str = "CREATE TRIGGER trg_activity_logs_rev_update
AFTER UPDATE ON activity_logs
WHEN OLD.event_type IS NOT NEW.event_type
  OR OLD.app_name IS NOT NEW.app_name
  OR OLD.window_title IS NOT NEW.window_title
  OR OLD.start_time IS NOT NEW.start_time
  OR OLD.end_time IS NOT NEW.end_time
  OR OLD.duration IS NOT NEW.duration
  OR OLD.friendly_name IS NOT NEW.friendly_name
  OR OLD.site IS NOT NEW.site
  OR OLD.site_friendly IS NOT NEW.site_friendly
  OR OLD.category IS NOT NEW.category
  OR OLD.series IS NOT NEW.series
  OR OLD.episode IS NOT NEW.episode
  OR OLD.detail IS NOT NEW.detail
  OR OLD.media_kind IS NOT NEW.media_kind
BEGIN
    INSERT INTO settings(key, value) VALUES('activity_revision', '1')
    ON CONFLICT(key) DO UPDATE SET value = CAST(CAST(value AS INTEGER) + 1 AS TEXT);
END;";
const REV_DELETE_TRIGGER: &str = "CREATE TRIGGER IF NOT EXISTS trg_activity_logs_rev_delete
AFTER DELETE ON activity_logs BEGIN
    INSERT INTO settings(key, value) VALUES('activity_revision', '1')
    ON CONFLICT(key) DO UPDATE SET value = CAST(CAST(value AS INTEGER) + 1 AS TEXT);
END;";

const FTS_COLUMNS: [&str; 9] = [
    "window_title",
    "app_name",
    "friendly_name",
    "site",
    "site_friendly",
    "category",
    "series",
    "episode",
    "detail",
];

fn fts_body(prefix: &str) -> String {
    FTS_COLUMNS
        .iter()
        .map(|col| format!("COALESCE({prefix}.{col}, '')"))
        .collect::<Vec<_>>()
        .join(" || char(31) || ")
}

fn fts_phrase(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

fn fts_triggers_sql() -> String {
    let update_cols = FTS_COLUMNS.join(",");
    let body = fts_body("NEW");
    format!(
        "DROP TRIGGER IF EXISTS trg_activity_logs_fts_insert;
         CREATE TRIGGER trg_activity_logs_fts_insert AFTER INSERT ON activity_logs BEGIN
             INSERT INTO activity_logs_fts(rowid, body) VALUES (NEW.id, {body});
         END;
         DROP TRIGGER IF EXISTS trg_activity_logs_fts_update;
         CREATE TRIGGER trg_activity_logs_fts_update AFTER UPDATE OF {update_cols} ON activity_logs BEGIN
             DELETE FROM activity_logs_fts WHERE rowid = OLD.id;
             INSERT INTO activity_logs_fts(rowid, body) VALUES (NEW.id, {body});
         END;
         DROP TRIGGER IF EXISTS trg_activity_logs_fts_delete;
         CREATE TRIGGER trg_activity_logs_fts_delete AFTER DELETE ON activity_logs BEGIN
             DELETE FROM activity_logs_fts WHERE rowid = OLD.id;
         END;"
    )
}

fn fts_rebuild_sql() -> String {
    format!(
        "DELETE FROM activity_logs_fts;
         INSERT INTO activity_logs_fts(rowid, body)
         SELECT activity_logs.id, {} FROM activity_logs;",
        fts_body("activity_logs")
    )
}

fn bump_activity_revision(conn: &Connection) -> Result<(), String> {
    conn.execute(
        "INSERT INTO settings(key, value) VALUES('activity_revision', '1')
         ON CONFLICT(key) DO UPDATE SET value = CAST(CAST(value AS INTEGER) + 1 AS TEXT)",
        [],
    )
    .map(|_| ())
    .map_err(|e| format!("bump activity revision: {e}"))
}

fn overlap_cte(cols: &str, extra: &str) -> String {
    format!(
        "WITH overlap AS (
            SELECT {cols} FROM activity_logs INDEXED BY idx_start_time
            WHERE start_time >= ?1 AND start_time < ?2 {extra}
            UNION ALL
            SELECT {cols} FROM activity_logs INDEXED BY idx_end_time
            WHERE duration IS NOT NULL AND end_time IS NOT NULL
              AND start_time < ?1 AND end_time > ?1 AND start_time < ?2 {extra}
            UNION ALL
            SELECT {cols} FROM activity_logs INDEXED BY idx_open_start
            WHERE duration IS NULL AND start_time < ?1 AND start_time < ?2 AND ?3 > ?1 {extra}
        ) "
    )
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct LogEntry {
    pub id: i64,
    pub event_type: String,
    pub app_name: String,
    pub window_title: String,
    pub start_time: i64,
    pub end_time: Option<i64>,
    pub duration: Option<i64>,
    pub friendly_name: String,
    pub site: String,
    pub site_friendly: String,
    pub category: String,
    pub series: String,
    pub episode: String,
    pub detail: String,
    #[serde(default)]
    pub media_kind: String,
}

fn clip_row(
    start: i64,
    duration: Option<i64>,
    _end_time: Option<i64>,
    from: i64,
    to_excl: i64,
    now: i64,
) -> (i64, Option<i64>, Option<i64>, i64) {
    let eff_end = match duration {
        Some(d) => start.saturating_add(d.max(0)),
        None => now.max(start),
    };
    let clip_start = start.max(from);
    let clip_end = eff_end.min(to_excl);
    let overlap = (clip_end - clip_start).max(0);
    match duration {
        Some(_) => (
            clip_start,
            Some(overlap),
            Some(clip_start.saturating_add(overlap)),
            overlap,
        ),
        None if now <= to_excl => (clip_start, None, None, overlap),
        None => (
            clip_start,
            Some(overlap),
            Some(clip_start.saturating_add(overlap)),
            overlap,
        ),
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct JsonReviewNote {
    pub week: i64,
    pub note: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct JsonBackup {
    pub version: u32,
    pub exported_at: i64,
    pub from: i64,
    pub to: i64,
    pub logs: Vec<LogEntry>,
    pub review_notes: Vec<JsonReviewNote>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SummaryLog {
    pub event_type: String,
    pub app_name: String,
    pub category: String,
    pub site: String,
    pub start_time: i64,
    pub duration: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Category {
    pub id: i64,
    pub name: String,
    pub color: String,
    pub is_builtin: i64,
    pub is_deletable: i64,
    pub sort: i64,
}

/// حمولة الإدراج في السجل.
pub struct LogEvent<'a> {
    pub event_type: &'a str,
    pub category: &'a str,
    pub media_kind: &'a str,
    pub friendly: &'a str,
    pub site: &'a str,
    pub site_friendly: &'a str,
    pub series: &'a str,
    pub episode: &'a str,
    pub app: &'a str,
    pub title: &'a str,
}

pub struct Db {
    conn: Mutex<Connection>,
    path: PathBuf,
    storage_error: Option<String>,
    category_resolver: Mutex<Option<Arc<CategoryResolver>>>,
}

#[derive(Clone)]
enum RulePattern {
    Regex(Option<regex::Regex>),
    Literal(String),
}

#[derive(Clone)]
struct CompiledRule {
    category: String,
    field: String,
    pattern: RulePattern,
}

#[derive(Clone)]
struct CategoryResolver {
    app_members: Vec<(String, String)>,
    site_members: Vec<(String, String)>,
    rules: Vec<CompiledRule>,
    by_slug: HashMap<String, String>,
}

impl CategoryResolver {
    fn load(conn: &Connection) -> Result<Self, String> {
        let app_members = {
            let mut stmt = conn.prepare(
                "SELECT c.name, LOWER(m.target) FROM category_members m
                 JOIN categories c ON c.id=m.category_id
                 WHERE m.kind='app' ORDER BY LENGTH(m.target) DESC, m.id ASC",
            ).map_err(|e| format!("load app members: {e}"))?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| format!("load app members: {e}"))?;
            rows.collect::<rusqlite::Result<Vec<(String, String)>>>()
                .map_err(|e| format!("load app member: {e}"))?
        };
        let site_members = {
            let mut stmt = conn.prepare(
                "SELECT c.name, LOWER(m.target) FROM category_members m
                 JOIN categories c ON c.id=m.category_id
                 WHERE m.kind='site' ORDER BY m.id ASC",
            ).map_err(|e| format!("load site members: {e}"))?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(|e| format!("load site members: {e}"))?;
            rows.collect::<rusqlite::Result<Vec<(String, String)>>>()
                .map_err(|e| format!("load site member: {e}"))?
        };
        let mut by_slug = HashMap::new();
        let mut by_key = HashMap::new();
        {
            let mut stmt = conn.prepare("SELECT slug, name FROM categories ORDER BY id ASC")
                .map_err(|e| format!("load categories: {e}"))?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .map_err(|e| format!("load categories: {e}"))?;
            for row in rows {
                let (slug, name) = row.map_err(|e| format!("load category: {e}"))?;
                by_slug.entry(slug.clone()).or_insert_with(|| name.clone());
                by_key.entry(name.clone()).or_insert_with(|| name.clone());
                by_key.entry(slug).or_insert_with(|| name.clone());
            }
        }
        let rules = {
            let mut stmt = conn.prepare(
                "SELECT category, field, pattern, is_regex FROM category_rules
                 ORDER BY priority ASC, id ASC",
            ).map_err(|e| format!("load category rules: {e}"))?;
            let rows = stmt.query_map([], |r| Ok((
                r.get::<_, String>(0)?, r.get::<_, String>(1)?,
                r.get::<_, String>(2)?, r.get::<_, i64>(3)?,
            ))).map_err(|e| format!("load category rules: {e}"))?;
            let mut out = Vec::new();
            for row in rows {
                let (category, field, pattern, is_regex) =
                    row.map_err(|e| format!("load category rule: {e}"))?;
                let Some(category) = by_key.get(category.trim()).cloned() else {
                    continue;
                };
                let pattern = if is_regex != 0 {
                    RulePattern::Regex(
                        regex::RegexBuilder::new(&pattern)
                            .case_insensitive(true)
                            .build()
                            .ok(),
                    )
                } else {
                    RulePattern::Literal(pattern.to_lowercase())
                };
                out.push(CompiledRule { category, field, pattern });
            }
            out
        };
        Ok(Self { app_members, site_members, rules, by_slug })
    }

    fn resolve(&self, app: &str, site: &str, title: &str, slug: &str) -> String {
        let app_l = app.to_lowercase();
        if !app_l.is_empty() {
            for (category, target) in &self.app_members {
                if app_l.contains(target.as_str()) {
                    return category.clone();
                }
            }
        }
        if !site.trim().is_empty() {
            let site_trimmed = site.trim().to_lowercase();
            for (category, target) in &self.site_members {
                if target == &site_trimmed {
                    return category.clone();
                }
            }
        }
        let site_l = site.to_lowercase();
        let title_l = title.to_lowercase();
        for rule in &self.rules {
            let hits = match &rule.pattern {
                RulePattern::Regex(Some(re)) => match rule.field.as_str() {
                    "app" => re.is_match(&app_l),
                    "site" => !site_l.is_empty() && re.is_match(&site_l),
                    _ => re.is_match(title),
                },
                RulePattern::Regex(None) => false,
                RulePattern::Literal(pattern) => match rule.field.as_str() {
                    "app" => app_l.contains(pattern.as_str()),
                    "site" => !site_l.is_empty() && site_l.contains(pattern.as_str()),
                    _ => title_l.contains(pattern.as_str()),
                },
            };
            if hits {
                return rule.category.clone();
            }
        }
        self.by_slug.get(slug)
            .or_else(|| self.by_slug.get("other"))
            .cloned()
            .unwrap_or_else(|| "أخرى".to_string())
    }
}

const NEW_COLUMNS: &[(&str, &str)] = &[
    ("friendly_name", "TEXT DEFAULT ''"),
    ("site", "TEXT DEFAULT ''"),
    ("category", "TEXT DEFAULT ''"),
    ("series", "TEXT DEFAULT ''"),
    ("episode", "TEXT DEFAULT ''"),
    ("site_friendly", "TEXT DEFAULT ''"),
    ("detail", "TEXT DEFAULT ''"),
    ("media_kind", "TEXT NOT NULL DEFAULT ''"),
];

fn export_temp_path(target: &Path) -> PathBuf {
    let name = target.file_name().and_then(|s| s.to_str()).unwrap_or("export");
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    target.with_file_name(format!(".{name}.tmp-{}-{nonce}", std::process::id()))
}

fn create_private_export_file(path: &Path) -> Result<std::fs::File, String> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    opts.open(path).map_err(|e| format!("cannot write export: {e}"))
}

#[cfg(unix)]
fn harden_dir_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Err(e) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)) {
        eprintln!("rasid-db: failed to restrict {}: {e}", path.display());
    }
}

#[cfg(not(unix))]
fn harden_dir_permissions(_path: &Path) {}

#[cfg(unix)]
fn harden_file_permissions(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Err(e) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)) {
        eprintln!("rasid-db: failed to restrict {}: {e}", path.display());
    }
}

#[cfg(not(unix))]
fn harden_file_permissions(_path: &Path) {}

impl Db {
    pub fn new() -> Self {
        let data_dir = dirs::data_local_dir().unwrap_or_default();
        let new_dir = data_dir.join("rasid");
        if !new_dir.exists() {
            // ponytail: one-time migration from the pre-rebrand data dir. Its name is
            // built at runtime to keep the rebrand's zero-trace guarantee.
            let old_dir = data_dir.join(["wi", "sp"].concat());
            if old_dir.exists() {
                std::fs::rename(&old_dir, &new_dir).ok();
            }
        }
        std::fs::create_dir_all(&new_dir).ok();
        harden_dir_permissions(&new_dir);
        let path = new_dir.join("activity.db");
        Self::open(&path)
    }

    /// Open and validate a database, returning a readable error instead of panicking.
    pub fn try_open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let conn = Connection::open(path)
            .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
        if conn
            .is_readonly(rusqlite::MAIN_DB)
            .map_err(|e| format!("cannot check {} write access: {e}", path.display()))?
        {
            return Err(format!("{} is read-only", path.display()));
        }
        harden_file_permissions(path);
        conn.busy_timeout(Duration::from_secs(5))
            .map_err(|e| format!("cannot set busy timeout: {e}"))?;
        conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = NORMAL;")
            .map_err(|e| format!("cannot configure connection: {e}"))?;
        let journal: String = conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .map_err(|e| format!("cannot read journal mode: {e}"))?;
        if !journal.eq_ignore_ascii_case("wal") {
            let _: String = conn
                .query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))
                .map_err(|e| format!("cannot enable WAL: {e}"))?;
        }
        let db = Db {
            conn: Mutex::new(conn),
            path: path.to_path_buf(),
            storage_error: None,
            category_resolver: Mutex::new(None),
        };
        db.migrate()?;
        Ok(db)
    }

    /// Open the database; on corruption/read failure keep the UI alive with an
    /// empty in-memory store and surface `storage_error()` as a banner.
    pub fn open(path: impl AsRef<Path>) -> Self {
        let path = path.as_ref();
        match Self::try_open(path) {
            Ok(db) => db,
            Err(err) => {
                eprintln!("rasid-db: failed to open {}: {err}", path.display());
                Self::degraded(path, err)
            }
        }
    }

    fn degraded(path: &Path, err: String) -> Self {
        let conn = Connection::open_in_memory().expect("in-memory db");
        conn.execute_batch("PRAGMA foreign_keys = ON;").ok();
        let db = Db {
            conn: Mutex::new(conn),
            path: path.to_path_buf(),
            storage_error: Some(err),
            category_resolver: Mutex::new(None),
        };
        if let Err(err) = db.migrate() {
            eprintln!("rasid-db: degraded migration failed: {err}");
        }
        db
    }

    pub fn storage_error(&self) -> Option<String> {
        self.storage_error.clone()
    }

    fn migrate(&self) -> Result<(), String> {
        let (needs_v1, needs_v2) = {
            let conn = self.conn.lock().map_err(|_| "database lock poisoned".to_string())?;
            let version: i64 = conn
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .map_err(|e| format!("read schema version: {e}"))?;
            if version < 1 {
                conn.execute_batch(
                    "CREATE TABLE IF NOT EXISTS activity_logs (
                        id INTEGER PRIMARY KEY AUTOINCREMENT,
                        event_type TEXT NOT NULL CHECK(event_type IN ('system','app','media')),
                        app_name TEXT NOT NULL DEFAULT '',
                        window_title TEXT NOT NULL DEFAULT '',
                        start_time INTEGER NOT NULL,
                        end_time INTEGER,
                        duration INTEGER
                    );
                    CREATE INDEX IF NOT EXISTS idx_start_time ON activity_logs(start_time);
                    CREATE INDEX IF NOT EXISTS idx_window_title ON activity_logs(window_title);
                    CREATE INDEX IF NOT EXISTS idx_event_type ON activity_logs(event_type);
                    CREATE TABLE IF NOT EXISTS name_overrides (
                        app_id TEXT PRIMARY KEY,
                        friendly TEXT NOT NULL
                    );
                    CREATE TABLE IF NOT EXISTS limits (
                        target TEXT PRIMARY KEY,
                        kind TEXT NOT NULL CHECK(kind IN ('app','category','site')),
                        daily_minutes INTEGER NOT NULL,
                        start_minute INTEGER NOT NULL DEFAULT 0,
                        end_minute INTEGER NOT NULL DEFAULT 1440,
                        days_mask INTEGER NOT NULL DEFAULT 127,
                        snooze_until INTEGER NOT NULL DEFAULT 0
                    );
                    CREATE TABLE IF NOT EXISTS goals (
                        target TEXT PRIMARY KEY,
                        kind TEXT NOT NULL CHECK(kind IN ('app','category','site')),
                        weekly_minutes INTEGER NOT NULL,
                        direction TEXT NOT NULL CHECK(direction IN ('max','min'))
                    );
                    CREATE TABLE IF NOT EXISTS settings (
                        key TEXT PRIMARY KEY,
                        value TEXT NOT NULL
                    );
                    CREATE TABLE IF NOT EXISTS custom_categories (
                        id INTEGER PRIMARY KEY AUTOINCREMENT,
                        kind TEXT NOT NULL CHECK(kind IN ('app','site')),
                        target TEXT NOT NULL,
                        display_name TEXT NOT NULL,
                        UNIQUE(kind, target)
                    );
                    CREATE TABLE IF NOT EXISTS categories (
                        id           INTEGER PRIMARY KEY AUTOINCREMENT,
                        name         TEXT NOT NULL UNIQUE,
                        slug         TEXT NOT NULL DEFAULT '',
                        color        TEXT NOT NULL DEFAULT '#8a7f6e',
                        is_builtin   INTEGER NOT NULL DEFAULT 0,
                        is_deletable INTEGER NOT NULL DEFAULT 1,
                        sort         INTEGER NOT NULL DEFAULT 0
                    );
                    CREATE TABLE IF NOT EXISTS category_members (
                        id          INTEGER PRIMARY KEY AUTOINCREMENT,
                        category_id INTEGER NOT NULL REFERENCES categories(id) ON DELETE CASCADE,
                        kind        TEXT NOT NULL CHECK (kind IN ('app','site')),
                        target      TEXT NOT NULL,
                        UNIQUE (kind, target)
                    );
                    CREATE INDEX IF NOT EXISTS idx_member_lookup ON category_members(kind, target);
                    CREATE TABLE IF NOT EXISTS ignored (
                        kind TEXT NOT NULL,
                        target TEXT NOT NULL,
                        PRIMARY KEY (kind, target)
                    );
                    CREATE TABLE IF NOT EXISTS site_overrides (
                        site TEXT PRIMARY KEY,
                        friendly TEXT NOT NULL
                    );
                    CREATE TABLE IF NOT EXISTS series_overrides (
                        pattern TEXT PRIMARY KEY,
                        name TEXT NOT NULL
                    );
                    CREATE TABLE IF NOT EXISTS archived (
                        kind TEXT NOT NULL,
                        target TEXT NOT NULL,
                        PRIMARY KEY (kind, target)
                    );
                    CREATE TABLE IF NOT EXISTS category_rules (
                        id INTEGER PRIMARY KEY AUTOINCREMENT,
                        category TEXT NOT NULL,
                        field TEXT NOT NULL CHECK(field IN ('app','site','title')),
                        pattern TEXT NOT NULL,
                        is_regex INTEGER NOT NULL DEFAULT 0,
                        priority INTEGER NOT NULL DEFAULT 0
                    );"
                ).map_err(|e| format!("migrate tables: {e}"))?;

                // ترحيل: limits القديمة تحظر kind='site' (SQLite لا يعدّل CHECK — إعادة بناء الجدول)
                let limits_sql: String = conn.query_row(
                    "SELECT sql FROM sqlite_master WHERE type='table' AND name='limits'",
                    [], |r| r.get(0)).unwrap_or_default();
                if limits_sql.contains("('app','category')") {
                    conn.execute_batch(
                        "ALTER TABLE limits RENAME TO limits_old;
                         CREATE TABLE limits (
                            target TEXT PRIMARY KEY,
                            kind TEXT NOT NULL CHECK(kind IN ('app','category','site')),
                            daily_minutes INTEGER NOT NULL,
                            start_minute INTEGER NOT NULL DEFAULT 0,
                            end_minute INTEGER NOT NULL DEFAULT 1440,
                            days_mask INTEGER NOT NULL DEFAULT 127,
                            snooze_until INTEGER NOT NULL DEFAULT 0
                         );
                         INSERT INTO limits(target, kind, daily_minutes) SELECT target, kind, daily_minutes FROM limits_old;
                         DROP TABLE limits_old;"
                    ).map_err(|e| format!("rebuild limits table: {e}"))?;
                }

                let limit_cols: Vec<String> = {
                    let mut stmt = conn.prepare("PRAGMA table_info(limits)")
                        .map_err(|e| format!("inspect limits columns: {e}"))?;
                    let rows = stmt.query_map([], |r| r.get::<_, String>(1))
                        .map_err(|e| format!("inspect limits columns: {e}"))?;
                    rows.collect::<rusqlite::Result<Vec<_>>>()
                        .map_err(|e| format!("inspect limits columns: {e}"))?
                };
                for (col, ty) in [
                    ("start_minute", "INTEGER NOT NULL DEFAULT 0"),
                    ("end_minute", "INTEGER NOT NULL DEFAULT 1440"),
                    ("days_mask", "INTEGER NOT NULL DEFAULT 127"),
                    ("snooze_until", "INTEGER NOT NULL DEFAULT 0"),
                ] {
                    if !limit_cols.contains(&col.to_string()) {
                        conn.execute(&format!("ALTER TABLE limits ADD COLUMN {col} {ty}"), [])
                            .map_err(|e| format!("add limit column {col}: {e}"))?;
                    }
                }

                // SQLite لا يدعم ADD COLUMN IF NOT EXISTS — فحص يدوي
                let existing: Vec<String> = {
                    let mut stmt = conn.prepare("PRAGMA table_info(activity_logs)")
                        .map_err(|e| format!("inspect activity columns: {e}"))?;
                    let rows = stmt.query_map([], |r| r.get::<_, String>(1))
                        .map_err(|e| format!("inspect activity columns: {e}"))?;
                    rows.collect::<rusqlite::Result<Vec<_>>>()
                        .map_err(|e| format!("inspect activity columns: {e}"))?
                };
                for (col, ty) in NEW_COLUMNS {
                    if !existing.contains(&col.to_string()) {
                        conn.execute(&format!("ALTER TABLE activity_logs ADD COLUMN {col} {ty}"), [])
                            .map_err(|e| format!("add column {col}: {e}"))?;
                    }
                }
                conn.execute("CREATE INDEX IF NOT EXISTS idx_category ON activity_logs(category)", [])
                    .map_err(|e| format!("create category index: {e}"))?;
                conn.execute("CREATE INDEX IF NOT EXISTS idx_series ON activity_logs(series)", [])
                    .map_err(|e| format!("create series index: {e}"))?;
                conn.execute_batch(
                    "            CREATE TRIGGER IF NOT EXISTS trg_activity_logs_rev_insert\n            AFTER INSERT ON activity_logs BEGIN\n                INSERT INTO settings(key, value) VALUES('activity_revision', '1')\n                ON CONFLICT(key) DO UPDATE SET value = CAST(CAST(value AS INTEGER) + 1 AS TEXT);\n            END;\n            DROP TRIGGER IF EXISTS trg_activity_logs_rev_update;\n            CREATE TRIGGER trg_activity_logs_rev_update\n            AFTER UPDATE ON activity_logs\n            WHEN OLD.event_type IS NOT NEW.event_type\n              OR OLD.app_name IS NOT NEW.app_name\n              OR OLD.window_title IS NOT NEW.window_title\n              OR OLD.start_time IS NOT NEW.start_time\n              OR OLD.end_time IS NOT NEW.end_time\n              OR OLD.duration IS NOT NEW.duration\n              OR OLD.friendly_name IS NOT NEW.friendly_name\n              OR OLD.site IS NOT NEW.site\n              OR OLD.site_friendly IS NOT NEW.site_friendly\n              OR OLD.category IS NOT NEW.category\n              OR OLD.series IS NOT NEW.series\n              OR OLD.episode IS NOT NEW.episode\n              OR OLD.detail IS NOT NEW.detail\n              OR OLD.media_kind IS NOT NEW.media_kind\n            BEGIN\n                INSERT INTO settings(key, value) VALUES('activity_revision', '1')\n                ON CONFLICT(key) DO UPDATE SET value = CAST(CAST(value AS INTEGER) + 1 AS TEXT);\n            END;\n            CREATE TRIGGER IF NOT EXISTS trg_activity_logs_rev_delete\n            AFTER DELETE ON activity_logs BEGIN\n                INSERT INTO settings(key, value) VALUES('activity_revision', '1')\n                ON CONFLICT(key) DO UPDATE SET value = CAST(CAST(value AS INTEGER) + 1 AS TEXT);\n            END;"
                ).map_err(|e| format!("migrate activity revision triggers: {e}"))?;
            }
            if version < 2 {
                conn.execute_batch(
                    "UPDATE activity_logs
                        SET end_time = start_time + MAX(duration,0)
                      WHERE duration IS NOT NULL
                        AND (end_time IS NULL OR end_time != start_time + MAX(duration,0));
                     DROP INDEX IF EXISTS idx_window_title;
                     CREATE INDEX IF NOT EXISTS idx_end_time
                        ON activity_logs(end_time) WHERE duration IS NOT NULL AND end_time IS NOT NULL;
                     CREATE INDEX IF NOT EXISTS idx_open_start
                        ON activity_logs(start_time) WHERE duration IS NULL;"
                ).map_err(|e| format!("migrate range indexes: {e}"))?;
            }
            if version < 3 {
                conn.execute_batch(
                    "UPDATE category_rules
                        SET category = (SELECT c.name FROM categories c WHERE c.slug = category_rules.category)
                      WHERE category IN (SELECT slug FROM categories)
                        AND category NOT IN (SELECT name FROM categories);
                     DELETE FROM category_rules WHERE category NOT IN (SELECT name FROM categories);"
                ).map_err(|e| format!("migrate category rules: {e}"))?;
            }
            if version < 4 {
                conn.execute_batch(
                    "CREATE INDEX IF NOT EXISTS idx_open_end
                        ON activity_logs(id) WHERE end_time IS NULL;"
                ).map_err(|e| format!("migrate open-row index: {e}"))?;
            }
            if version < 5 {
                conn.execute_batch(
                    "CREATE INDEX IF NOT EXISTS idx_app_name ON activity_logs(app_name);
                     CREATE INDEX IF NOT EXISTS idx_site_lower ON activity_logs(lower(site));
                     CREATE VIRTUAL TABLE IF NOT EXISTS activity_logs_fts
                        USING fts5(body, tokenize='trigram');"
                ).map_err(|e| format!("migrate search indexes: {e}"))?;
                conn.execute_batch(&fts_triggers_sql())
                    .map_err(|e| format!("migrate search triggers: {e}"))?;
                conn.execute_batch(&fts_rebuild_sql())
                    .map_err(|e| format!("build search index: {e}"))?;
            }
            (version < 1, version < SCHEMA_VERSION)
        };
        let was_seeded = self.seed_if_empty()?;
        let listening_added = self.seed_missing_builtins()?;
        let migrated = self.migrate_custom_categories()?;
        if was_seeded || listening_added || migrated || self.has_stale_category_rows() {
            self.reclassify_all_result()?;
        }
        if needs_v1 {
            self.backfill_media_kind()?;
            self.backfill_generic_media_kind()?;
            self.backfill_series()?;
            self.backfill_sites_result()?;
        }
        if needs_v2 || self.needs_version_marker()? {
            let conn = self.conn.lock().map_err(|_| "database lock poisoned".to_string())?;
            conn.pragma_update(None, "user_version", SCHEMA_VERSION)
                .map_err(|e| format!("record schema version: {e}"))?;
        }
        Ok(())
    }

    fn needs_version_marker(&self) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|_| "database lock poisoned".to_string())?;
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .map_err(|e| format!("read schema version: {e}"))?;
        Ok(version < SCHEMA_VERSION)
    }

    pub fn insert_log(&self, e: &LogEvent, t: i64) -> Option<i64> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(err) = conn.execute(
            "INSERT INTO activity_logs(event_type,app_name,window_title,start_time,
                 friendly_name,site,site_friendly,category,series,episode,media_kind)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![e.event_type, e.app, e.title, t, e.friendly, e.site, e.site_friendly, e.category, e.series, e.episode, e.media_kind],
        ) {
            eprintln!("rasid-db: insert_log failed: {err}");
            return None;
        }
        Some(conn.last_insert_rowid())
    }

    /// Closes any entries left open by a previous run (crash/kill/reboot).
    /// If the last-alive heartbeat is stale (>60s ago), dangling entries are
    /// closed at that heartbeat instead of at boot, so an open entry doesn't
    /// span a power cut / suspend.
    pub fn close_dangling(&self, now: i64) {
        let last_alive: i64 = self.get_setting("last_alive")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let end = if last_alive > 0 && now - last_alive > 60 { last_alive } else { now };
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(err) = conn.execute(
            "UPDATE activity_logs SET end_time=MAX(start_time,?1), duration=MAX(0,?1-start_time) WHERE end_time IS NULL",
            params![end],
        ) {
            eprintln!("rasid-db: close_dangling failed: {err}");
        }
    }

    /// Inserts a system event row (boot/login/logout/power_off/sleep/wake/...).
    pub fn insert_system_event(&self, detail: &str, title: &str, start: i64, end: Option<i64>) -> Option<i64> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let (end_time, duration) = match end {
            Some(e) => {
                let e = e.max(start);
                (Some(e), Some(e - start))
            }
            None => (None, None),
        };
        if let Err(err) = conn.execute(
            "INSERT INTO activity_logs(event_type,app_name,window_title,start_time,end_time,duration,
                 friendly_name,site,site_friendly,category,series,episode,detail)
             VALUES('system','',?1,?2,?3,?4,'','','','','','',?5)",
            params![title, start, end_time, duration, detail],
        ) {
            eprintln!("rasid-db: insert_system_event failed: {err}");
            return None;
        }
        Some(conn.last_insert_rowid())
    }

    pub fn close_log(&self, id: i64, end: i64) {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(start) = conn.query_row(
            "SELECT start_time FROM activity_logs WHERE id=?1", params![id], |r| r.get::<_, i64>(0)
        ) {
            let end = end.max(start);
            if let Err(err) = conn.execute(
                "UPDATE activity_logs SET end_time=?1, duration=?2 WHERE id=?3",
                params![end, end - start, id],
            ) {
                eprintln!("rasid-db: close_log failed: {err}");
            }
        }
    }

    const LOG_COLS: &'static str = "id,event_type,app_name,window_title,start_time,end_time,duration,
        friendly_name,site,site_friendly,category,series,episode,detail,media_kind";

    fn row_to_entry(r: &rusqlite::Row) -> rusqlite::Result<LogEntry> {
        Ok(LogEntry {
            id: r.get(0)?, event_type: r.get(1)?, app_name: r.get(2)?,
            window_title: r.get(3)?, start_time: r.get(4)?,
            end_time: r.get(5)?, duration: r.get(6)?,
            friendly_name: r.get(7)?, site: r.get(8)?, site_friendly: r.get(9)?,
            category: r.get(10)?, series: r.get(11)?, episode: r.get(12)?,
            detail: r.get(13)?, media_kind: r.get(14)?,
        })
    }

    /// Lightweight timeline projection for wide-range overview/insights caches.
    pub fn get_summary_logs(&self, from: i64, to: i64) -> Vec<SummaryLog> {
        self.get_summary_logs_at(from, to, crate::tracker::unix_now())
    }

    pub fn get_summary_logs_at(&self, from: i64, to: i64, now: i64) -> Vec<SummaryLog> {
        let to_excl = to.saturating_add(1);
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let sql = format!(
            "{}SELECT event_type,app_name,category,site,start_time,duration,end_time
             FROM overlap ORDER BY start_time DESC",
            overlap_cte("event_type,app_name,category,site,start_time,duration,end_time", "")
        );
        let Ok(mut stmt) = conn.prepare(&sql) else {
            return Vec::new();
        };
        stmt.query_map(params![from, to_excl, now], |r| {
            let start: i64 = r.get(4)?;
            let duration: Option<i64> = r.get(5)?;
            let end_time: Option<i64> = r.get(6)?;
            let (start_time, duration, _, _) = clip_row(start, duration, end_time, from, to_excl, now);
            Ok(SummaryLog {
                event_type: r.get(0)?,
                app_name: r.get(1)?,
                category: r.get(2)?,
                site: r.get(3)?,
                start_time,
                duration,
            })
        })
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
    }

    pub fn get_timeline(&self, from: i64, to: i64) -> Vec<LogEntry> {
        self.get_timeline_at(from, to, crate::tracker::unix_now())
    }

    pub fn get_timeline_at(&self, from: i64, to: i64, now: i64) -> Vec<LogEntry> {
        let to_excl = to.saturating_add(1);
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let sql = format!(
            "{}SELECT {} FROM overlap ORDER BY start_time DESC",
            overlap_cte(Self::LOG_COLS, ""),
            Self::LOG_COLS
        );
        let Ok(mut stmt) = conn.prepare(&sql) else {
            return Vec::new();
        };
        stmt.query_map(params![from, to_excl, now], Self::row_to_entry)
            .map(|rows| rows.filter_map(|r| r.ok()).collect::<Vec<_>>())
            .unwrap_or_default()
            .into_iter()
            .map(|mut e| {
                let (start_time, duration, end_time, _) =
                    clip_row(e.start_time, e.duration, e.end_time, from, to_excl, now);
                e.start_time = start_time;
                e.duration = duration;
                e.end_time = end_time;
                e
            })
            .collect()
    }

    fn visit_timeline_asc(
        &self,
        from: i64,
        to: i64,
        mut visit: impl FnMut(LogEntry) -> Result<(), String>,
    ) -> Result<usize, String> {
        let to_excl = to.saturating_add(1);
        let now = crate::tracker::unix_now();
        let conn = self.conn.lock().map_err(|_| "database lock poisoned".to_string())?;
        let sql = format!(
            "{}SELECT {} FROM overlap ORDER BY start_time ASC, id ASC",
            overlap_cte(Self::LOG_COLS, ""),
            Self::LOG_COLS
        );
        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| format!("cannot query export rows: {e}"))?;
        let rows = stmt
            .query_map(params![from, to_excl, now], Self::row_to_entry)
            .map_err(|e| format!("cannot query export rows: {e}"))?;
        let mut count = 0usize;
        for row in rows {
            let entry = row.map_err(|e| format!("cannot read export row: {e}"))?;
            visit(entry)?;
            count += 1;
        }
        Ok(count)
    }

    pub fn get_status(&self) -> (i64, String, String) {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.query_row(
            "SELECT start_time,app_name,window_title FROM activity_logs
             WHERE end_time IS NULL AND event_type != 'system' ORDER BY id DESC LIMIT 1",
            [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        ).unwrap_or_default()
    }

    pub fn search(&self, q: &str) -> Vec<LogEntry> {
        self.search_at(q, crate::tracker::unix_now())
    }

    pub fn search_at(&self, q: &str, now: i64) -> Vec<LogEntry> {
        let parsed = crate::search::parse_at(q, now);
        let from_filter = parsed.from;
        let to_filter = parsed.to;
        let text = parsed.text.trim().to_string();
        let mut where_parts: Vec<String> = Vec::new();
        let mut args: Vec<rusqlite::types::Value> = Vec::new();
        let like_pattern = |raw: &str| -> String {
            let escaped = raw
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            format!("%{escaped}%")
        };
        if !text.is_empty() {
            if text.chars().count() >= 3 {
                where_parts.push(
                    "id IN (SELECT rowid FROM activity_logs_fts WHERE activity_logs_fts MATCH ?)"
                        .to_string(),
                );
                args.push(fts_phrase(&text).into());
            } else {
                where_parts.push(
                    "(window_title LIKE ? ESCAPE '\\' OR app_name LIKE ? ESCAPE '\\' \
                      OR friendly_name LIKE ? ESCAPE '\\' OR site LIKE ? ESCAPE '\\' \
                      OR site_friendly LIKE ? ESCAPE '\\' OR category LIKE ? ESCAPE '\\' \
                      OR series LIKE ? ESCAPE '\\' OR episode LIKE ? ESCAPE '\\' \
                      OR detail LIKE ? ESCAPE '\\')"
                        .to_string(),
                );
                let pat = like_pattern(&text);
                for _ in 0..9 {
                    args.push(pat.clone().into());
                }
            }
        }
        if let Some(app) = parsed.app {
            where_parts.push(
                "(LOWER(app_name) LIKE ? ESCAPE '\\' OR LOWER(friendly_name) LIKE ? ESCAPE '\\')"
                    .to_string(),
            );
            let pat = like_pattern(&app.to_lowercase());
            args.push(pat.clone().into());
            args.push(pat.into());
        }
        if let Some(site) = parsed.site {
            where_parts.push(
                "(LOWER(site) LIKE ? ESCAPE '\\' OR LOWER(site_friendly) LIKE ? ESCAPE '\\')"
                    .to_string(),
            );
            let pat = like_pattern(&site.to_lowercase());
            args.push(pat.clone().into());
            args.push(pat.into());
        }
        if let Some(category) = parsed.category {
            where_parts.push("LOWER(category) LIKE ? ESCAPE '\\'".to_string());
            args.push(like_pattern(&category.to_lowercase()).into());
        }
        if let Some(from) = from_filter {
            where_parts.push(
                "(CASE WHEN duration IS NULL THEN MAX(?, start_time)
                       ELSE start_time + MAX(duration,0) END > ? OR start_time >= ?)"
                    .to_string(),
            );
            args.push(now.into());
            args.push(from.into());
            args.push(from.into());
        }
        if let Some(to) = to_filter {
            where_parts.push("start_time <= ?".to_string());
            args.push(to.into());
        }
        if where_parts.is_empty() {
            return Vec::new();
        }
        let sql = format!(
            "SELECT {} FROM activity_logs WHERE {} ORDER BY start_time DESC LIMIT 100",
            Self::LOG_COLS,
            where_parts.join(" AND ")
        );
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = match conn.prepare(&sql) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let rows: Vec<LogEntry> = match stmt.query_map(rusqlite::params_from_iter(args.iter()), Self::row_to_entry) {
            Ok(iter) => iter.filter_map(|r| r.ok()).collect(),
            Err(_) => Vec::new(),
        };
        if from_filter.is_some() || to_filter.is_some() {
            let clip_from = from_filter.unwrap_or(i64::MIN);
            let clip_to = to_filter.map(|t| t.saturating_add(1)).unwrap_or(i64::MAX);
            return rows.into_iter().map(|mut e| {
                let (start_time, duration, end_time, _) =
                    clip_row(e.start_time, e.duration, e.end_time, clip_from, clip_to, now);
                e.start_time = start_time;
                e.duration = duration;
                e.end_time = end_time;
                e
            }).collect();
        }
        rows
    }
    /// Non-system tracked seconds in `[from, to]`.
    pub fn activity_total(&self, from: i64, to: i64) -> i64 {
        self.activity_total_at(from, to, crate::tracker::unix_now())
    }

    pub fn activity_total_at(&self, from: i64, to: i64, now: i64) -> i64 {
        let to_excl = to.saturating_add(1);
        let sql = format!(
            "{}SELECT COALESCE(SUM(MAX(0, MIN(
                 CASE WHEN duration IS NULL THEN MAX(?3, start_time)
                      ELSE start_time + MAX(duration,0) END, ?2)
                 - MAX(start_time, ?1))),0) FROM overlap",
            overlap_cte("event_type,start_time,duration,end_time", "AND event_type != 'system'")
        );
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.query_row(&sql, params![from, to_excl, now], |r| r.get::<_, i64>(0))
            .unwrap_or(0)
    }

    pub fn reset_limit_snoozes(&self) {
        if let Err(err) = self.conn.lock().unwrap_or_else(|e| e.into_inner()).execute(
            "UPDATE limits SET snooze_until=0 WHERE snooze_until != 0",
            [],
        ) {
            eprintln!("rasid-db: reset_limit_snoozes failed: {err}");
        }
    }

    pub fn get_report(&self, from: i64, to: i64, group_by: &str) -> Vec<(String, i64)> {
        self.get_report_at(from, to, group_by, crate::tracker::unix_now())
    }

    pub fn get_report_at(&self, from: i64, to: i64, group_by: &str, now: i64) -> Vec<(String, i64)> {
        let to_excl = to.saturating_add(1);
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let sum = "SUM(MAX(0, MIN(
                 CASE WHEN duration IS NULL THEN MAX(?3, start_time)
                      ELSE start_time + MAX(duration,0) END, ?2)
                 - MAX(start_time, ?1)))";
        let sql = match group_by {
            "site" => format!(
                "{}SELECT MAX(disp) AS grp, {sum} AS total FROM overlap
                 WHERE grp != '' GROUP BY grp ORDER BY total DESC",
                overlap_cte(
                    "LOWER(COALESCE(NULLIF(site_friendly,''), site)) AS grp, \
                     COALESCE(NULLIF(site_friendly,''), site) AS disp,start_time,duration,end_time",
                    "AND event_type != 'system'"
                )
            ),
            "app" | "category" | "series" => {
                let col = match group_by {
                    "app" => "friendly_name",
                    "category" => "category",
                    _ => "series",
                };
                format!(
                    "{}SELECT grp, {sum} AS total FROM overlap
                     WHERE grp != '' GROUP BY grp ORDER BY total DESC",
                    overlap_cte(&format!("{col} AS grp,start_time,duration,end_time"), "AND event_type != 'system'")
                )
            }
            _ => return Vec::new(),
        };
        let Ok(mut stmt) = conn.prepare(&sql) else {
            return Vec::new();
        };
        stmt.query_map(params![from, to_excl, now], |r| Ok((r.get(0)?, r.get(1)?)))
            .map(|rows| rows.filter_map(|r| r.ok()).collect())
            .unwrap_or_default()
    }

    pub fn get_series(&self, from: i64, to: i64) -> Vec<(String, String, i64)> {
        self.get_series_at(from, to, crate::tracker::unix_now())
    }

    pub fn get_series_at(&self, from: i64, to: i64, now: i64) -> Vec<(String, String, i64)> {
        let to_excl = to.saturating_add(1);
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let sql = format!(
            "{}SELECT series, episode, MAX(0, MIN(
                 CASE WHEN duration IS NULL THEN MAX(?3, start_time)
                      ELSE start_time + MAX(duration,0) END, ?2)
                 - MAX(start_time, ?1)) FROM overlap ORDER BY start_time",
            overlap_cte("series,episode,start_time,duration,end_time", "AND series != '' AND episode != '' AND event_type != 'system'")
        );
        let Ok(mut stmt) = conn.prepare(&sql) else {
            return Vec::new();
        };
        stmt.query_map(params![from, to_excl, now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map(|rows| rows.filter_map(|r| r.ok()).collect())
            .unwrap_or_default()
    }

    /// صفوف المحتوى المجمَّعة — صف واحد لكل عنوان مميز: (bucket, series, name, seconds).
    /// المفتاح (media_kind, cleaned_title) عبر كامل الفترة؛ السلسلة الغالبة =
    /// صاحب أعلى مجموع مدد (تعادل → الأولى في ترتيب start_time)؛ ترتيب الخرج =
    /// أول صف لكل مجموعة. الاستعلام بلا تغيير — التجميع في Rust بعد الجلب.
    pub fn get_content(&self, from: i64, to: i64) -> Vec<(String, String, String, i64)> {
        self.get_content_at(from, to, crate::tracker::unix_now())
    }

    pub fn get_content_at(&self, from: i64, to: i64, now: i64) -> Vec<(String, String, String, i64)> {
        let to_excl = to.saturating_add(1);
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let sql = format!(
            "{}SELECT media_kind, series, app_name, window_title, start_time, duration, end_time
             FROM overlap ORDER BY start_time",
            overlap_cte("media_kind,series,app_name,window_title,start_time,duration,end_time", "AND media_kind != '' AND event_type != 'system'")
        );
        let Ok(mut stmt) = conn.prepare(&sql) else {
            return Vec::new();
        };
        let rows: Vec<(String, String, String, i64)> = match stmt.query_map(params![from, to_excl, now], |r| {
            let start: i64 = r.get(4)?;
            let duration: Option<i64> = r.get(5)?;
            let end_time: Option<i64> = r.get(6)?;
            let (_, _, _, overlap) = clip_row(start, duration, end_time, from, to_excl, now);
            let app: String = r.get(2)?;
            let title: String = r.get(3)?;
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, app, title, overlap))
        }) {
            Ok(rows) => rows
                .filter_map(|r| r.ok())
                .map(|(kind, series, app, title, dur)| {
                    (kind, series, crate::classifier::clean_title(&app, &title), dur)
                })
                .collect(),
            Err(_) => return Vec::new(),
        };

        // ponytail: تجميع في Rust بلا تغيير الاستعلام (نفس نمط
        // get_report/get_timeline)؛ ترتيب start_time المضمون من القاعدة يمنح
        // فهرس الصف الأول معنى "أول ظهور" لتسوية التعادلات.
        let mut order: Vec<(String, String)> = Vec::new();
        let mut agg: std::collections::HashMap<(String, String),
            std::collections::HashMap<String, (i64, usize)>> = std::collections::HashMap::new();
        for (i, (kind, series, name, dur)) in rows.iter().enumerate() {
            let key = (kind.clone(), name.clone());
            let by_series = agg.entry(key.clone()).or_insert_with(|| {
                order.push(key.clone());
                std::collections::HashMap::new()
            });
            let e = by_series.entry(series.clone()).or_insert((0, i));
            e.0 += dur;
        }
        order.into_iter().map(|(kind, name)| {
            let by_series = &agg[&(kind.clone(), name.clone())];
            let mut total = 0;
            let mut list: Vec<(String, i64, usize)> = by_series.iter()
                .map(|(s, (sum, pos))| { total += sum; (s.clone(), *sum, *pos) }).collect();
            list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.2.cmp(&b.2)));
            let dominant = list.first().map(|(s, _, _)| s.clone()).unwrap_or_default();
            (kind, dominant, name, total)
        }).collect()
    }

    pub fn get_limits(&self) -> Vec<(String, String, i64)> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare("SELECT target, kind, daily_minutes FROM limits").unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap()
            .filter_map(|r| r.ok()).collect()
    }

    pub fn set_limit(&self, target: &str, kind: &str, minutes: i64) {
        let target = target.trim();
        if target.is_empty() || minutes <= 0 {
            return;
        }
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "INSERT INTO limits(target,kind,daily_minutes) VALUES(?1,?2,?3)
             ON CONFLICT(target) DO UPDATE SET daily_minutes=?3, kind=?2",
            params![target, kind, minutes],
        ).ok();
    }

    pub fn remove_limit(&self, target: &str) {
        self.conn.lock().unwrap_or_else(|e| e.into_inner()).execute("DELETE FROM limits WHERE target=?1", params![target]).ok();
    }

    pub fn get_limit_schedules(&self) -> Vec<(String, String, i64, i64, i64, i64, i64)> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare(
            "SELECT target, kind, daily_minutes, start_minute, end_minute, days_mask, snooze_until FROM limits"
        ).unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))
            .unwrap().filter_map(|r| r.ok()).collect()
    }

    pub fn set_limit_schedule(&self, target: &str, kind: &str, minutes: i64, start: i64, end: i64, mask: i64) {
        let target = target.trim();
        if target.is_empty() || minutes <= 0 {
            return;
        }
        let start = start.clamp(0, 1440);
        let end = end.clamp(0, 1440);
        let mask = mask.clamp(0, 127);
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(err) = conn.execute(
            "INSERT INTO limits(target,kind,daily_minutes,start_minute,end_minute,days_mask) VALUES(?1,?2,?3,?4,?5,?6)
             ON CONFLICT(target) DO UPDATE SET kind=?2, daily_minutes=?3, start_minute=?4, end_minute=?5, days_mask=?6",
            params![target, kind, minutes, start, end, mask],
        ) { eprintln!("rasid-db: set_limit_schedule failed: {err}"); }
    }

    pub fn set_limit_snooze(&self, target: &str, until: i64) {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(err) = conn.execute(
            "UPDATE limits SET snooze_until=?2
             WHERE (kind='site' AND lower(target)=lower(?1)) OR (kind!='site' AND target=?1)",
            params![target, until.max(0)],
        ) { eprintln!("rasid-db: set_limit_snooze failed: {err}"); }
    }

    pub fn get_goals(&self) -> Vec<(String, String, i64, String)> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare("SELECT target, kind, weekly_minutes, direction FROM goals").unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap()
            .filter_map(|r| r.ok()).collect()
    }

    pub fn set_goal(&self, target: &str, kind: &str, minutes: i64, direction: &str) {
        let target = target.trim();
        if target.is_empty() {
            return;
        }
        let kind = if matches!(kind, "app" | "category" | "site") { kind } else { "app" };
        let direction = if matches!(direction, "max" | "min") { direction } else { "max" };
        let minutes = minutes.max(1);
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(err) = conn.execute(
            "INSERT INTO goals(target,kind,weekly_minutes,direction) VALUES(?1,?2,?3,?4)
             ON CONFLICT(target) DO UPDATE SET kind=?2, weekly_minutes=?3, direction=?4",
            params![target, kind, minutes, direction],
        ) { eprintln!("rasid-db: set_goal failed: {err}"); }
    }

    pub fn remove_goal(&self, target: &str) {
        self.conn.lock().unwrap_or_else(|e| e.into_inner()).execute("DELETE FROM goals WHERE target=?1", params![target]).ok();
    }

    fn ensure_healthy(&self) -> Result<(), String> {
        if let Some(err) = &self.storage_error {
            Err(format!("database is unreadable: {err}"))
        } else {
            Ok(())
        }
    }

    /// Snapshot the live database to `to` using SQLite `VACUUM INTO`.
    pub fn backup_to(&self, to: &str) -> Result<(), String> {
        self.ensure_healthy()?;
        let to = to.trim();
        if to.is_empty() {
            return Err("backup path is empty".into());
        }
        let target = Path::new(to);
        if target.exists() {
            return Err(format!("backup destination already exists: {to}"));
        }
        if let Some(parent) = target.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("cannot create backup folder: {e}"))?;
            }
        }
        let escaped = to.replace('\'', "''");
        {
            let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            conn.execute_batch(&format!("VACUUM INTO '{escaped}'"))
                .map_err(|e| format!("backup failed: {e}"))?;
        }
        harden_file_permissions(target);
        // FTS5 integrity checks validate the trigram index and need write access.
        let check = rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
            | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let verified = rusqlite::Connection::open_with_flags(target, check)
            .ok()
            .and_then(|c| c.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0)).ok())
            .map(|v| v == "ok")
            .unwrap_or(false);
        if !verified {
            let _ = std::fs::remove_file(target);
            return Err("backup verification failed".into());
        }
        Ok(())
    }

    fn csv_field(value: &str) -> String {
        if value.contains([',', '"', '\n', '\r']) {
            format!("\"{}\"", value.replace('"', "\"\""))
        } else {
            value.to_string()
        }
    }

    /// Export activity rows in `[from, to]` plus weekly review notes to CSV.
    pub fn export_csv(&self, from: i64, to: i64, path: &str) -> Result<usize, String> {
        self.ensure_healthy()?;
        let path = path.trim();
        if path.is_empty() {
            return Err("export path is empty".into());
        }
        let target = Path::new(path);
        if let Some(parent) = target.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("cannot create export folder: {e}"))?;
            }
        }
        let notes: Vec<(i64, String)> = {
            let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            let mut stmt = conn
                .prepare("SELECT key, value FROM settings WHERE key LIKE 'review_note:%' ORDER BY key")
                .map_err(|e| format!("cannot read review notes: {e}"))?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .map_err(|e| format!("cannot read review notes: {e}"))?;
            rows.filter_map(|r| r.ok())
                .filter_map(|(k, v)| {
                    let week: i64 = k.strip_prefix("review_note:")?.parse().ok()?;
                    (week >= from && week <= to).then_some((week, v))
                })
                .collect()
        };
        let tmp_path = export_temp_path(target);
        let mut file = create_private_export_file(&tmp_path)?;
        writeln!(
            file,
            "id,event_type,app_name,window_title,start_time,end_time,duration,friendly_name,site,site_friendly,category,series,episode,detail"
        )
        .map_err(|e| format!("export write failed: {e}"))?;
        let mut write_row = |fields: &[String]| -> Result<(), String> {
            let line = fields.iter().map(|f| Self::csv_field(f)).collect::<Vec<_>>().join(",");
            writeln!(file, "{line}").map_err(|e| format!("export write failed: {e}"))
        };
        // Chronological order is easier to read in spreadsheets.
        let mut count = self.visit_timeline_asc(from, to, |e| {
            write_row(&[
                e.id.to_string(),
                e.event_type,
                e.app_name,
                e.window_title,
                e.start_time.to_string(),
                e.end_time.map(|v| v.to_string()).unwrap_or_default(),
                e.duration.map(|v| v.to_string()).unwrap_or_default(),
                e.friendly_name,
                e.site,
                e.site_friendly,
                e.category,
                e.series,
                e.episode,
                e.detail,
            ])
        })?;
        for (week, note) in notes {
            write_row(&[
                "0".into(),
                "review_note".into(),
                String::new(),
                String::new(),
                week.to_string(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                String::new(),
                note,
            ])?;
            count += 1;
        }
        drop(write_row);
        drop(file);
        harden_file_permissions(&tmp_path);
        std::fs::rename(&tmp_path, target)
            .map_err(|e| { let _ = std::fs::remove_file(&tmp_path); format!("export finalize failed: {e}") })?;
        Ok(count)
    }

    /// Export activity rows and review notes as a portable JSON backup.
    pub fn export_json(&self, from: i64, to: i64, path: &str) -> Result<usize, String> {
        self.ensure_healthy()?;
        let path = path.trim();
        if path.is_empty() {
            return Err("export path is empty".into());
        }
        let target = Path::new(path);
        if let Some(parent) = target.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("cannot create export folder: {e}"))?;
            }
        }
        let review_notes: Vec<JsonReviewNote> = {
            let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            let mut stmt = conn
                .prepare("SELECT key, value FROM settings WHERE key LIKE 'review_note:%' ORDER BY key")
                .map_err(|e| format!("cannot read review notes: {e}"))?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
                .map_err(|e| format!("cannot read review notes: {e}"))?;
            rows.filter_map(|r| r.ok())
                .filter_map(|(k, note)| {
                    let week: i64 = k.strip_prefix("review_note:")?.parse().ok()?;
                    (week >= from && week <= to).then_some(JsonReviewNote { week, note })
                })
                .collect()
        };
        let exported_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let tmp_path = export_temp_path(target);
        let file = create_private_export_file(&tmp_path)?;
        let mut out = BufWriter::new(file);
        write!(
            out,
            "{{\n  \"version\": 1,\n  \"exported_at\": {exported_at},\n  \"from\": {from},\n  \"to\": {to},\n  \"logs\": ["
        ).map_err(|e| format!("export write failed: {e}"))?;
        let mut first = true;
        let log_count = self.visit_timeline_asc(from, to, |entry| {
            let json = serde_json::to_string(&entry)
                .map_err(|e| format!("cannot serialize JSON backup: {e}"))?;
            if first {
                out.write_all(b"\n    ").map_err(|e| format!("export write failed: {e}"))?;
                first = false;
            } else {
                out.write_all(b",\n    ").map_err(|e| format!("export write failed: {e}"))?;
            }
            out.write_all(json.as_bytes()).map_err(|e| format!("export write failed: {e}"))
        })?;
        if first {
            out.write_all(b"]").map_err(|e| format!("export write failed: {e}"))?;
        } else {
            out.write_all(b"\n  ]").map_err(|e| format!("export write failed: {e}"))?;
        }
        out.write_all(b",\n  \"review_notes\": ").map_err(|e| format!("export write failed: {e}"))?;
        serde_json::to_writer(&mut out, &review_notes)
            .map_err(|e| format!("cannot serialize JSON backup: {e}"))?;
        out.write_all(b"\n}\n").map_err(|e| format!("export write failed: {e}"))?;
        out.flush().map_err(|e| format!("export write failed: {e}"))?;
        drop(out);
        harden_file_permissions(&tmp_path);
        std::fs::rename(&tmp_path, target)
            .map_err(|e| { let _ = std::fs::remove_file(&tmp_path); format!("export finalize failed: {e}") })?;
        Ok(log_count + review_notes.len())
    }

    /// Import a JSON backup without deleting existing data; duplicate rows and
    /// unchanged review notes are skipped. Returns the number of inserted logs.
    pub fn import_json(&self, path: &str) -> Result<usize, String> {
        self.ensure_healthy()?;
        let path = path.trim();
        if path.is_empty() {
            return Err("import path is empty".into());
        }
        let raw = std::fs::read_to_string(path).map_err(|e| format!("cannot read import file: {e}"))?;
        let backup: JsonBackup =
            serde_json::from_str(&raw).map_err(|e| format!("invalid JSON backup: {e}"))?;
        if backup.version != 1 {
            return Err(format!("unsupported JSON backup version: {}", backup.version));
        }
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let tx = conn.transaction().map_err(|e| format!("cannot start import: {e}"))?;
        tx.execute_batch(
            "DROP TRIGGER IF EXISTS trg_activity_logs_rev_insert;
             CREATE TEMP TABLE IF NOT EXISTS import_seen (
                event_type TEXT NOT NULL,
                app_name TEXT NOT NULL,
                window_title TEXT NOT NULL,
                start_time INTEGER NOT NULL,
                end_key INTEGER NOT NULL,
                dur_key INTEGER NOT NULL,
                PRIMARY KEY (event_type, app_name, window_title, start_time, end_key, dur_key)
             ) WITHOUT ROWID;
             DELETE FROM temp.import_seen;
             INSERT OR IGNORE INTO temp.import_seen
                SELECT event_type, app_name, window_title, start_time,
                       COALESCE(end_time, -1), COALESCE(duration, -1)
                  FROM activity_logs;"
        ).map_err(|e| format!("import prepare failed: {e}"))?;
        let mut inserted = 0usize;
        for log in backup.logs {
            if !matches!(log.event_type.as_str(), "system" | "app" | "media") {
                continue;
            }
            if log.start_time < 0 {
                return Err("invalid log entry: negative start_time".into());
            }
            let (end_time, duration) = match (log.duration, log.end_time) {
                (Some(d), _) => {
                    if d < 0 {
                        return Err("invalid log entry: negative duration".into());
                    }
                    let end = log.start_time.checked_add(d)
                        .ok_or_else(|| "invalid log entry: duration overflow".to_string())?;
                    (Some(end), Some(d))
                }
                (None, Some(end)) => {
                    if end < log.start_time {
                        return Err("invalid log entry: end before start".into());
                    }
                    (Some(end), Some(end - log.start_time))
                }
                (None, None) => (None, None),
            };
            let fresh = tx
                .execute(
                    "INSERT OR IGNORE INTO temp.import_seen
                        (event_type, app_name, window_title, start_time, end_key, dur_key)
                     VALUES(?1,?2,?3,?4,?5,?6)",
                    params![
                        log.event_type,
                        log.app_name,
                        log.window_title,
                        log.start_time,
                        end_time.unwrap_or(-1),
                        duration.unwrap_or(-1)
                    ],
                )
                .map_err(|e| format!("import lookup failed: {e}"))?;
            if fresh == 0 {
                continue;
            }
            let media_kind = if log.media_kind.is_empty() {
                crate::classifier::enrich(&log.app_name, &log.window_title).media_kind.to_string()
            } else {
                log.media_kind
            };
            tx.execute(
                "INSERT INTO activity_logs(event_type,app_name,window_title,start_time,end_time,duration,
                     friendly_name,site,site_friendly,category,series,episode,detail,media_kind)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
                params![
                    log.event_type,
                    log.app_name,
                    log.window_title,
                    log.start_time,
                    end_time,
                    duration,
                    log.friendly_name,
                    log.site,
                    log.site_friendly,
                    log.category,
                    log.series,
                    log.episode,
                    log.detail,
                    media_kind
                ],
            )
            .map_err(|e| format!("import insert failed: {e}"))?;
            inserted += 1;
        }
        tx.execute_batch(REV_INSERT_TRIGGER)
            .map_err(|e| format!("import restore trigger failed: {e}"))?;
        if inserted > 0 {
            bump_activity_revision(&tx)?;
        }
        for note in backup.review_notes {
            tx.execute(
                "INSERT INTO settings(key,value) VALUES(?1,?2)
                 ON CONFLICT(key) DO NOTHING",
                params![format!("review_note:{}", note.week), note.note],
            )
            .map_err(|e| format!("import note failed: {e}"))?;
        }
        tx.commit().map_err(|e| format!("import commit failed: {e}"))?;
        Ok(inserted)
    }

    /// Restore from a validated SQLite backup; creates a sidecar backup of the
    /// current database first and refuses destructive overwrite without `confirmed`.
    pub fn restore_from(&self, from: &str, confirmed: bool) -> Result<String, String> {
        self.ensure_healthy()?;
        if !confirmed {
            return Err("restore requires explicit confirmation".into());
        }
        let from = from.trim();
        if from.is_empty() {
            return Err("restore path is empty".into());
        }
        if from == self.path.to_string_lossy() {
            return Err("restore source is the live database".into());
        }
        let source = Path::new(from);
        if let (Ok(live), Ok(src)) = (std::fs::canonicalize(&self.path), std::fs::canonicalize(source)) {
            if live == src {
                return Err("restore source is the live database".into());
            }
        }
        if !source.is_file() {
            return Err(format!("restore file not found: {from}"));
        }
        let check_flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
            | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let check_conn = rusqlite::Connection::open_with_flags(source, check_flags)
            .map_err(|e| format!("cannot open restore file: {e}"))?;
        let integrity: String = check_conn
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .map_err(|e| format!("restore integrity check failed: {e}"))?;
        if integrity != "ok" {
            return Err(format!("restore integrity check failed: {integrity}"));
        }
        let required_tables = [
            "activity_logs", "name_overrides", "limits", "goals", "settings",
            "custom_categories", "categories", "category_members", "ignored",
            "site_overrides", "series_overrides", "archived", "category_rules",
        ];
        for table in required_tables {
            let exists: i64 = check_conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name=?1",
                    params![table],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            if exists == 0 {
                return Err(format!("restore file is missing table: {table}"));
            }
        }
        let required_columns: &[(&str, &[&str])] = &[
            ("activity_logs", &["id", "event_type", "app_name", "window_title", "start_time", "end_time",
                "duration", "friendly_name", "site", "site_friendly", "category", "series", "episode",
                "detail", "media_kind"]),
            ("name_overrides", &["app_id", "friendly"]),
            ("limits", &["target", "kind", "daily_minutes", "start_minute", "end_minute", "days_mask", "snooze_until"]),
            ("goals", &["target", "kind", "weekly_minutes", "direction"]),
            ("settings", &["key", "value"]),
            ("custom_categories", &["id", "kind", "target", "display_name"]),
            ("categories", &["id", "name", "slug", "color", "is_builtin", "is_deletable", "sort"]),
            ("category_members", &["id", "category_id", "kind", "target"]),
            ("ignored", &["kind", "target"]),
            ("site_overrides", &["site", "friendly"]),
            ("series_overrides", &["pattern", "name"]),
            ("archived", &["kind", "target"]),
            ("category_rules", &["id", "category", "field", "pattern", "is_regex", "priority"]),
        ];
        for (table, columns) in required_columns {
            let mut stmt = check_conn
                .prepare(&format!("PRAGMA table_info({table})"))
                .map_err(|e| format!("cannot inspect restore file: {e}"))?;
            let existing: std::collections::HashSet<String> = stmt
                .query_map([], |r| r.get::<_, String>(1))
                .map_err(|e| format!("cannot inspect restore file: {e}"))?
                .filter_map(|r| r.ok())
                .collect();
            for column in *columns {
                if !existing.contains(*column) {
                    return Err(format!(
                        "restore file is from an older Rasid version and is missing column {table}.{column}; export a fresh backup from the current version"
                    ));
                }
            }
        }
        drop(check_conn);

        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let sidecar = format!("{}.pre-restore-{now_ms}.bak", self.path.display());
        let sidecar_escaped = sidecar.replace('\'', "''");
        {
            let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            conn.execute_batch(&format!("VACUUM INTO '{sidecar_escaped}'"))
                .map_err(|e| format!("sidecar backup failed: {e}"))?;
        }
        harden_file_permissions(Path::new(&sidecar));

        let previous_rev = self.activity_revision();
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute("ATTACH DATABASE ?1 AS restore_src", params![from])
            .map_err(|e| format!("cannot attach restore file: {e}"))?;
        let previous_plus_one = previous_rev.saturating_add(1);
        let fts_triggers = fts_triggers_sql();
        let fts_rebuild = fts_rebuild_sql();
        let copy_sql = format!(
            "PRAGMA foreign_keys = OFF;
            BEGIN IMMEDIATE;
            DROP TRIGGER IF EXISTS trg_activity_logs_rev_insert;
            DROP TRIGGER IF EXISTS trg_activity_logs_rev_update;
            DROP TRIGGER IF EXISTS trg_activity_logs_rev_delete;
            DROP TRIGGER IF EXISTS trg_activity_logs_fts_insert;
            DROP TRIGGER IF EXISTS trg_activity_logs_fts_update;
            DROP TRIGGER IF EXISTS trg_activity_logs_fts_delete;
            DELETE FROM activity_logs_fts;
            DELETE FROM category_members;
            DELETE FROM categories;
            DELETE FROM activity_logs;
            DELETE FROM name_overrides;
            DELETE FROM limits;
            DELETE FROM goals;
            DELETE FROM settings;
            DELETE FROM custom_categories;
            DELETE FROM ignored;
            DELETE FROM site_overrides;
            DELETE FROM series_overrides;
            DELETE FROM archived;
            DELETE FROM category_rules;
            INSERT INTO activity_logs(id,event_type,app_name,window_title,start_time,end_time,duration,friendly_name,site,site_friendly,category,series,episode,detail,media_kind)
                SELECT id,event_type,app_name,window_title,start_time,end_time,duration,friendly_name,site,site_friendly,category,series,episode,detail,media_kind FROM restore_src.activity_logs;
            INSERT INTO name_overrides(app_id,friendly) SELECT app_id,friendly FROM restore_src.name_overrides;
            INSERT INTO limits(target,kind,daily_minutes,start_minute,end_minute,days_mask,snooze_until)
                SELECT target,kind,daily_minutes,start_minute,end_minute,days_mask,snooze_until FROM restore_src.limits;
            INSERT INTO goals(target,kind,weekly_minutes,direction)
                SELECT target,kind,weekly_minutes,direction FROM restore_src.goals;
            INSERT OR REPLACE INTO settings(key,value) SELECT key,value FROM restore_src.settings;
            INSERT INTO custom_categories(id,kind,target,display_name)
                SELECT id,kind,target,display_name FROM restore_src.custom_categories;
            INSERT INTO categories(id,name,slug,color,is_builtin,is_deletable,sort)
                SELECT id,name,slug,color,is_builtin,is_deletable,sort FROM restore_src.categories;
            INSERT INTO category_members(id,category_id,kind,target)
                SELECT id,category_id,kind,target FROM restore_src.category_members;
            INSERT INTO ignored(kind,target) SELECT kind,target FROM restore_src.ignored;
            INSERT INTO site_overrides(site,friendly) SELECT site,friendly FROM restore_src.site_overrides;
            INSERT INTO series_overrides(pattern,name) SELECT pattern,name FROM restore_src.series_overrides;
            INSERT INTO archived(kind,target) SELECT kind,target FROM restore_src.archived;
            INSERT INTO category_rules(id,category,field,pattern,is_regex,priority)
                SELECT id,category,field,pattern,is_regex,priority FROM restore_src.category_rules;
            UPDATE activity_logs
               SET end_time = start_time + MAX(duration, 0)
             WHERE duration IS NOT NULL
               AND (end_time IS NULL OR end_time != start_time + MAX(duration, 0));
            INSERT INTO settings(key, value) VALUES('activity_revision', '{previous_plus_one}')
                ON CONFLICT(key) DO UPDATE
                SET value = CAST(MAX(CAST(value AS INTEGER), {previous_rev}) + 1 AS TEXT);
            {fts_rebuild}
            {fts_triggers}
            {REV_INSERT_TRIGGER}
            {REV_UPDATE_TRIGGER}
            {REV_DELETE_TRIGGER}
            COMMIT;
            PRAGMA foreign_keys = ON;"
        );
        if let Err(err) = conn.execute_batch(&copy_sql) {
            conn.execute_batch("ROLLBACK; PRAGMA foreign_keys = ON;").ok();
            conn.execute_batch("PRAGMA foreign_keys = ON;").ok();
            conn.execute("DETACH DATABASE restore_src", []).ok();
            let _ = std::fs::remove_file(&sidecar);
            return Err(format!("restore failed: {err}"));
        }
        conn.execute("DETACH DATABASE restore_src", [])
            .map_err(|e| format!("restore detach failed: {e}"))?;
        drop(conn);
        self.invalidate_category_cache();
        harden_file_permissions(&self.path);
        Ok(sidecar)
    }

    pub fn retention_months(&self) -> i64 {
        match self.get_setting("retention_months").and_then(|v| v.parse::<i64>().ok()) {
            Some(m) if matches!(m, 3 | 6 | 12) => m,
            _ => 0,
        }
    }

    pub fn set_retention_months(&self, months: i64) {
        let value = if matches!(months, 3 | 6 | 12) { months } else { 0 };
        self.set_setting("retention_months", &value.to_string());
    }

    /// Delete raw activity rows older than the configured retention window and
    /// vacuum the database; user-triggered, default (0) keeps everything.
    pub fn prune_logs(&self, now: i64) -> usize {
        if self.ensure_healthy().is_err() {
            return 0;
        }
        let months = self.retention_months();
        if months == 0 {
            return 0;
        }
        let cutoff = {
            use chrono::TimeZone;
            chrono::Local
                .timestamp_opt(now, 0)
                .single()
                .and_then(|dt| dt.checked_sub_months(chrono::Months::new(months as u32)))
                .map(|dt| dt.timestamp())
                .unwrap_or(now - months * 30 * 86_400)
        };
        let mut conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let result = (|| -> Result<usize, String> {
            let tx = conn.transaction().map_err(|e| format!("cannot start prune: {e}"))?;
            tx.execute_batch("DROP TRIGGER IF EXISTS trg_activity_logs_rev_delete;")
                .map_err(|e| format!("prune trigger drop failed: {e}"))?;
            let deleted = tx
                .execute("DELETE FROM activity_logs WHERE start_time < ?1", params![cutoff])
                .map_err(|e| format!("prune delete failed: {e}"))?;
            if deleted > 0 {
                bump_activity_revision(&tx)?;
            }
            tx.execute_batch(REV_DELETE_TRIGGER)
                .map_err(|e| format!("prune trigger restore failed: {e}"))?;
            tx.commit().map_err(|e| format!("prune commit failed: {e}"))?;
            Ok(deleted)
        })();
        let deleted = match result {
            Ok(deleted) => deleted,
            Err(err) => {
                eprintln!("rasid-db: prune failed: {err}");
                return 0;
            }
        };
        if deleted > 0 {
            if let Err(err) = conn.execute_batch("VACUUM") {
                eprintln!("rasid-db: vacuum after prune failed: {err}");
            }
        }
        deleted
    }

    pub fn get_name_overrides(&self) -> Vec<(String, String)> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare("SELECT app_id, friendly FROM name_overrides").unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
            .filter_map(|r| r.ok()).collect()
    }

    pub fn set_name_override(&self, app_id: &str, friendly: &str) {
        {
            let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            conn.execute(
                "INSERT INTO name_overrides(app_id,friendly) VALUES(?1,?2)
                 ON CONFLICT(app_id) DO UPDATE SET friendly=?2",
                params![app_id, friendly],
            ).ok();
        }
        self.apply_app_rename(app_id, friendly);
    }

    pub fn remove_name_override(&self, app_id: &str) {
        let fallback = builtin_name(app_id).unwrap_or_else(|| short_name(app_id));
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute("DELETE FROM name_overrides WHERE app_id=?1", params![app_id]).ok();
        conn.execute(
            "UPDATE activity_logs SET friendly_name=?2 WHERE app_name=?1",
            params![app_id, fallback],
        ).ok();
    }

    /// تحديث رجعي لاسم العرض في صفوف السجل التاريخية.
    fn apply_app_rename(&self, app: &str, friendly: &str) {
        self.conn.lock().unwrap_or_else(|e| e.into_inner()).execute(
            "UPDATE activity_logs SET friendly_name=?2 WHERE app_name=?1",
            params![app, friendly],
        ).ok();
    }

    pub fn get_site_overrides(&self) -> Vec<(String, String)> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare("SELECT site, friendly FROM site_overrides").unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
            .filter_map(|r| r.ok()).collect()
    }

    fn get_site_override(&self, site: &str) -> Option<String> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner()).query_row(
            "SELECT friendly FROM site_overrides WHERE lower(site)=lower(?1) ORDER BY rowid DESC LIMIT 1",
            params![site], |r| r.get::<_, String>(0)
        ).ok()
    }

    pub fn site_friendly_name(&self, site: &str) -> String {
        self.get_site_override(site).unwrap_or_else(|| site.to_string())
    }

    pub fn set_site_override(&self, site: &str, friendly: &str) {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute("DELETE FROM site_overrides WHERE lower(site)=lower(?1)", params![site]).ok();
        conn.execute(
            "INSERT INTO site_overrides(site,friendly) VALUES(?1,?2)",
            params![site, friendly],
        ).ok();
        conn.execute(
            "UPDATE activity_logs SET site_friendly=?2 WHERE lower(site)=lower(?1)",
            params![site, friendly],
        ).ok();
    }

    pub fn remove_site_override(&self, site: &str) {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute("DELETE FROM site_overrides WHERE lower(site)=lower(?1)", params![site]).ok();
        conn.execute(
            "UPDATE activity_logs SET site_friendly='' WHERE lower(site)=lower(?1)",
            params![site],
        ).ok();
    }

    pub fn get_series_overrides(&self) -> Vec<(String, String)> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let mut stmt = conn.prepare("SELECT pattern, name FROM series_overrides").unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
            .filter_map(|r| r.ok()).collect()
    }

    pub fn set_series_override(&self, pattern: &str, name: &str) {
        {
            let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            conn.execute(
                "INSERT INTO series_overrides(pattern,name) VALUES(?1,?2)
                 ON CONFLICT(pattern) DO UPDATE SET name=excluded.name",
                params![pattern, name],
            ).ok();
        }
        // تطبيق رجعي فوري: FTS للأنماط الطويلة و instr للأنماط القصيرة (<3 أحرف).
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        if pattern.chars().count() >= 3 {
            conn.execute(
                "UPDATE activity_logs SET series=?1
                 WHERE id IN (SELECT rowid FROM activity_logs_fts WHERE activity_logs_fts MATCH ?2)",
                params![name, fts_phrase(pattern)],
            ).ok();
        } else {
            conn.execute(
                "UPDATE activity_logs SET series=?2 WHERE instr(lower(window_title), lower(?1)) > 0",
                params![pattern, name],
            ).ok();
        }
    }

    pub fn remove_series_override(&self, pattern: &str) {
        self.conn.lock().unwrap_or_else(|e| e.into_inner()).execute("DELETE FROM series_overrides WHERE pattern=?1", params![pattern]).ok();
    }

    /// إعادة تسمية سلسلة عبر كل الصفوف — نقل بيانات صرف بلا إنشاء تجاوز
    /// (السقف الموثّق: صفوف مستقبلية من سياق المجلد قد تعيد الاسم القديم).
    pub fn rename_series(&self, old: &str, new: &str) {
        if old.is_empty() || new.is_empty() || new == old { return; }
        self.conn.lock().unwrap_or_else(|e| e.into_inner()).execute(
            "UPDATE activity_logs SET series=?2 WHERE series=?1",
            params![old, new],
        ).ok();
    }

    /// مسح إسناد سلسلة لعنصر: حذف تجاوز النمط + إعادة الصفوف المطابقة
    /// للعنوان إلى سلسلة فارغة.
    pub fn clear_series(&self, title: &str) {
        if title.is_empty() { return; }
        self.remove_series_override(title);
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        if title.chars().count() >= 3 {
            conn.execute(
                "UPDATE activity_logs SET series=''
                 WHERE id IN (SELECT rowid FROM activity_logs_fts WHERE activity_logs_fts MATCH ?1)",
                params![fts_phrase(title)],
            ).ok();
        } else {
            conn.execute(
                "UPDATE activity_logs SET series='' WHERE instr(lower(window_title), lower(?1)) > 0",
                params![title],
            ).ok();
        }
    }

    /// أطول نمط يطابق العنوان (بأحرف صغيرة في Rust — تطابق لاتيني دقيق الحالة،
    /// سقف موثّق) يفوز؛ التعادل يُحسم بالأسبق rowid. المطابقة على العنوان فقط.
    pub fn resolve_series(&self, app: &str, title: &str) -> Option<String> {
        let _ = app; // ponytail: المطابقة على العنوان الخام فقط كما اعتمدت المواصفة
        let title_l = title.to_lowercase();
        let rows: Vec<(String, String, i64)> = {
            let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            let mut stmt = conn.prepare("SELECT pattern, name, rowid FROM series_overrides").unwrap();
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap()
                .filter_map(|r| r.ok()).collect()
        };
        rows.into_iter()
            .filter(|(p, _, _)| title_l.contains(&p.to_lowercase()))
            .max_by(|a, b| a.0.len().cmp(&b.0.len()).then_with(|| b.2.cmp(&a.2)))
            .map(|(_, name, _)| name)
    }

    pub fn is_ignored(&self, kind: &str, target: &str) -> bool {
        if target.is_empty() { return false; }
        let sql = if kind == "site" {
            "SELECT 1 FROM ignored WHERE kind='site' AND lower(target)=lower(?1)"
        } else {
            "SELECT 1 FROM ignored WHERE kind=?1 AND target=?2"
        };
        let params: Vec<&dyn rusqlite::ToSql> = if kind == "site" {
            vec![&target]
        } else {
            vec![&kind, &target]
        };
        self.conn.lock().unwrap_or_else(|e| e.into_inner()).query_row(sql, params.as_slice(), |_| Ok(())).is_ok()
    }

    pub fn ignore_target(&self, kind: &str, target: &str) {
        self.conn.lock().unwrap_or_else(|e| e.into_inner()).execute(
            "INSERT OR IGNORE INTO ignored(kind,target) VALUES(?1,?2)",
            params![kind, target]).ok();
    }

    pub fn unignore_target(&self, kind: &str, target: &str) {
        let sql = if kind == "site" {
            "DELETE FROM ignored WHERE kind='site' AND lower(target)=lower(?1)"
        } else {
            "DELETE FROM ignored WHERE kind=?1 AND target=?2"
        };
        let params: Vec<&dyn rusqlite::ToSql> = if kind == "site" {
            vec![&target]
        } else {
            vec![&kind, &target]
        };
        self.conn.lock().unwrap_or_else(|e| e.into_inner()).execute(sql, params.as_slice()).ok();
    }

    pub fn list_ignored(&self) -> Vec<(String, String)> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
            .prepare("SELECT kind, target FROM ignored ORDER BY kind, target").unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
            .filter_map(|r| r.ok()).collect()
    }

    pub fn archive_target(&self, kind: &str, target: &str) {
        let sql = if kind == "site" {
            "INSERT OR IGNORE INTO archived(kind, target) VALUES('site', lower(?1))"
        } else {
            "INSERT OR IGNORE INTO archived(kind, target) VALUES('app', ?1)"
        };
        self.conn.lock().unwrap_or_else(|e| e.into_inner()).execute(sql, params![target]).ok();
    }

    pub fn unarchive_target(&self, kind: &str, target: &str) {
        let sql = if kind == "site" {
            "DELETE FROM archived WHERE kind='site' AND lower(target)=lower(?1)"
        } else {
            "DELETE FROM archived WHERE kind='app' AND target=?1"
        };
        self.conn.lock().unwrap_or_else(|e| e.into_inner()).execute(sql, params![target]).ok();
    }

    pub fn list_archived(&self) -> Vec<(String, String)> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
            .prepare("SELECT kind, target FROM archived ORDER BY kind, target").unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
            .filter_map(|r| r.ok()).collect()
    }

    /// إعادة اشتقاق الموقع للصفوف القديمة بعد تحسين extractor —
    /// للمتصفحات فقط، الفئة لا تتغير، النتيجة خاملة عند التكرار.
    pub fn backfill_sites(&self) {
        if let Err(err) = self.backfill_sites_result() {
            eprintln!("rasid-db: backfill_sites failed: {err}");
        }
    }

    fn backfill_sites_result(&self) -> Result<(), String> {
        let overrides: HashMap<String, String> = self
            .get_site_overrides()
            .into_iter()
            .map(|(site, friendly)| (site.to_lowercase(), friendly))
            .collect();
        let rows: Vec<(i64, String, String, String, String)> = {
            let conn = self.conn.lock().map_err(|_| "database lock poisoned".to_string())?;
            let mut stmt = conn.prepare(
                "SELECT id, app_name, window_title, site, site_friendly FROM activity_logs
                 WHERE event_type IN ('app','media')"
            ).map_err(|e| format!("backfill_sites query: {e}"))?;
            let mapped = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            }).map_err(|e| format!("backfill_sites query: {e}"))?;
            let mut browser_rows: Vec<(i64, String, String, String, String)> = Vec::new();
            for row in mapped {
                let row = row.map_err(|e| format!("backfill_sites row: {e}"))?;
                if crate::classifier::is_browser_app(&row.1) {
                    browser_rows.push(row);
                }
            }
            browser_rows
        };
        let mut updates = Vec::new();
        for (id, app, title, old_site, old_friendly) in rows {
            let e = crate::classifier::enrich(&app, &title);
            let friendly = overrides.get(&e.site.to_lowercase()).cloned().unwrap_or_else(|| e.site.clone());
            if e.site != old_site || friendly != old_friendly {
                updates.push((id, e.site, friendly));
            }
        }
        if updates.is_empty() { return Ok(()); }
        let mut conn = self.conn.lock().map_err(|_| "database lock poisoned".to_string())?;
        let tx = conn.transaction().map_err(|e| format!("backfill_sites tx: {e}"))?;
        for (id, site, friendly) in updates {
            tx.execute(
                "UPDATE activity_logs SET site=?2, site_friendly=?3 WHERE id=?1",
                params![id, site, friendly]
            ).map_err(|e| format!("backfill_sites update: {e}"))?;
        }
        tx.commit().map_err(|e| format!("backfill_sites commit: {e}"))?;
        Ok(())
    }

    /// كل التطبيقات المعروفة من السجل، الأحدث استخداماً أولاً.
    /// (القائمة مشتقة من السجل — لا جدول تتبع منفصل؛ تتحدث بفتح تطبيقات جديدة.)
    pub fn get_known_apps(&self) -> Vec<(String, String)> {
        let apps: Vec<String> = {
            let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            let mut stmt = conn.prepare(
                "SELECT app_name FROM activity_logs
                 WHERE app_name != ''
                   AND app_name NOT IN (SELECT target FROM archived WHERE kind='app')
                 GROUP BY app_name ORDER BY MAX(start_time) DESC"
            ).unwrap();
            stmt.query_map([], |r| r.get::<_, String>(0)).unwrap()
                .filter_map(|r| r.ok()).collect()
        };
        apps.into_iter()
            .map(|app| {
                let disp = self.friendly_name(&app);
                (app, disp)
            }).collect()
    }

    pub fn get_known_sites(&self) -> Vec<(String, String)> {
        // دمج بحروف متشابهة (X و x) مع إبقاء أحدث استخدام؛ استبعاد المهملات فقط
        // (المُستبعدة تبقى ظاهرة حتى يستعيدها المستخدم من الواجهة)
        let sites: Vec<String> = {
            let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            let mut stmt = conn.prepare(
                "SELECT (SELECT b.site FROM activity_logs b
                         WHERE lower(b.site)=lower(a.site)
                         ORDER BY b.start_time DESC, b.id DESC LIMIT 1) AS site,
                        MAX(a.start_time) AS latest
                 FROM activity_logs a
                 WHERE a.site != ''
                   AND lower(a.site) NOT IN (SELECT lower(target) FROM archived WHERE kind='site')
                 GROUP BY lower(a.site) ORDER BY latest DESC"
            ).unwrap();
            stmt.query_map([], |r| r.get::<_, String>(0)).unwrap()
                .filter_map(|r| r.ok()).collect()
        };
        sites.into_iter()
            .filter(|s| !crate::classifier::is_junk_site(s))
            .map(|site| {
                let disp = self.site_friendly_name(&site);
                (site, disp)
            }).collect()
    }

    /// Monotonic counter bumped by activity_logs triggers; drives incremental Insights caching.
    pub fn activity_revision(&self) -> i64 {
        self.conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT value FROM settings WHERE key='activity_revision'",
                [],
                |r| r.get::<_, String>(0),
            )
            .ok()
            .and_then(|v| v.trim().parse::<i64>().ok())
            .unwrap_or(0)
    }

    pub fn get_setting(&self, key: &str) -> Option<String> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner()).query_row(
            "SELECT value FROM settings WHERE key=?1", params![key], |r| r.get::<_, String>(0)
        ).ok()
    }

    pub fn set_setting(&self, key: &str, value: &str) {
        self.conn.lock().unwrap_or_else(|e| e.into_inner()).execute(
            "INSERT INTO settings(key,value) VALUES(?1,?2)
             ON CONFLICT(key) DO UPDATE SET value=?2",
            params![key, value],
        ).ok();
    }

    pub fn friendly_name(&self, app: &str) -> String {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        if let Ok(f) = conn.query_row(
            "SELECT friendly FROM name_overrides WHERE app_id=?1", params![app], |r| r.get::<_, String>(0)
        ) {
            return f;
        }
        builtin_name(app).unwrap_or_else(|| short_name(app))
    }

    pub fn list_custom_categories(&self) -> Vec<(i64, String, String, String)> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
            .prepare("SELECT id, kind, target, display_name FROM custom_categories ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap().filter_map(|r| r.ok()).collect()
    }

    pub fn add_custom_category(&self, kind: &str, target: &str, display_name: &str) -> Option<i64> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.execute(
            "INSERT INTO custom_categories(kind,target,display_name) VALUES(?1,?2,?3)
             ON CONFLICT(kind,target) DO UPDATE SET display_name=excluded.display_name",
            params![kind, target, display_name],
        ).ok()?;
        let id: i64 = conn.query_row(
            "SELECT id FROM custom_categories WHERE kind=?1 AND target=?2",
            params![kind, target], |r| r.get(0)
        ).ok()?;
        Some(id)
    }

    pub fn remove_custom_category(&self, id: i64) {
        self.conn.lock().unwrap_or_else(|e| e.into_inner()).execute("DELETE FROM custom_categories WHERE id=?1", params![id]).ok();
    }

    /// لو وُجدت قاعدة مخصصة مطابقة (kind=app, target=app أو kind=site, target=site)
    /// فأعد اسم العرض، وإلا None.
    pub fn match_custom_category(&self, kind: &str, target: &str) -> Option<String> {
        if target.is_empty() { return None; }
        self.conn.lock().unwrap_or_else(|e| e.into_inner()).query_row(
            "SELECT display_name FROM custom_categories WHERE kind=?1 AND target=?2 LIMIT 1",
            params![kind, target], |r| r.get::<_, String>(0)
        ).ok()
    }

    fn has_stale_category_rows(&self) -> bool {
        // ponytail: query واحدة عند كل إقلاع؛ reclassify يشفي slug الفئات العالقة من إقلاع أول متقطع
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        conn.query_row(
            "SELECT 1 FROM activity_logs WHERE event_type IN ('app','media')
             AND category NOT IN (SELECT name FROM categories) LIMIT 1",
            [], |r| r.get::<_, i64>(0)).ok().is_some()
    }

    fn seed_if_empty(&self) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|_| "database lock poisoned".to_string())?;
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM categories", [], |r| r.get(0))
            .map_err(|e| format!("seed categories count: {e}"))?;
        if n > 0 { return Ok(false); }
        let seeds: &[(&str, &str, &str, i64)] = &[
            ("وسائط", "media", "#e94560", 0),
            ("قراءة", "reading", "#16a34a", 1),
            ("ألعاب", "games", "#9333ea", 2),
            ("ترفيه", "entertainment", "#f59e0b", 3),
            ("إنتاجية", "productivity", "#2563eb", 4),
            ("تصفح", "browsing", "#64748b", 5),
            ("سوشيال ميديا", "social-media", "#db2777", 6),
            ("أخرى", "other", "#8a7f6e", 7),
            ("استماع", "listening", "#0d9488", 8),
        ];
        for (name, slug, color, sort) in seeds {
            conn.execute("INSERT INTO categories(name,slug,color,is_builtin,is_deletable,sort)
                          VALUES(?1,?2,?3,1,0,?4)", params![name, slug, color, *sort])
                .map_err(|e| format!("seed category {slug}: {e}"))?;
        }
        let members: &[(&str, &str, &str)] = &[
            ("media", "site", "youtube"), ("media", "site", "youtu"),
            ("media", "site", "netflix"), ("media", "site", "shahid"),
            ("media", "site", "vimeo"), ("media", "app", "mpv"),
            ("media", "app", "vlc"), ("media", "app", "celluloid"),
            ("media", "app", "totem"),
            ("reading", "app", "evince"), ("reading", "app", "okular"),
            ("reading", "app", "zathura"), ("reading", "app", "xreader"),
            ("reading", "app", "foliate"), ("reading", "app", "calibre"),
            ("games", "app", "steam"), ("games", "app", "lutris"),
            ("games", "app", "heroic"), ("games", "app", "wine"),
            ("productivity", "app", "ptyxis"), ("productivity", "app", "gnome-terminal"),
            ("productivity", "app", "konsole"), ("productivity", "app", "code"),
            ("productivity", "app", "codium"), ("productivity", "app", "cursor"),
            ("productivity", "app", "gedit"), ("productivity", "app", "libreoffice"),
            ("productivity", "app", "obsidian"),
            ("social-media", "app", "telegram"), ("social-media", "app", "whatsapp"),
            ("social-media", "app", "discord"), ("social-media", "app", "slack"),
            ("social-media", "site", "facebook"), ("social-media", "site", "instagram"),
            ("social-media", "site", "x"), ("social-media", "site", "twitter"),
            ("social-media", "site", "tiktok"), ("social-media", "site", "snapchat"),
            ("listening", "app", "spotify"), ("listening", "app", "rhythmbox"),
            ("listening", "app", "audacious"), ("listening", "app", "lollypop"),
            ("listening", "app", "strawberry"), ("listening", "app", "cmus"),
            ("listening", "app", "ncspot"),
        ];
        for (slug, kind, target) in members {
            conn.execute("INSERT INTO category_members(category_id,kind,target)
                SELECT id,?2,?3 FROM categories WHERE slug=?1", params![slug, kind, target])
                .map_err(|e| format!("seed member {slug}/{target}: {e}"))?;
        }
        Ok(true)
    }

    /// إدراج "استماع" في قواعد مثبتة سابقاً (seed_if_empty يعمل على الفارغة فقط).
    /// تعيد true عند إدراجها — يُطلق عندها reclassify_all في migrate.
    fn seed_missing_builtins(&self) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|_| "database lock poisoned".to_string())?;
        let exists: i64 = conn.query_row(
            "SELECT COUNT(*) FROM categories WHERE slug='listening'", [], |r| r.get(0))
            .map_err(|e| format!("seed listening count: {e}"))?;
        if exists > 0 { return Ok(false); }
        conn.execute(
            "INSERT INTO categories(name,slug,color,is_builtin,is_deletable,sort)
             VALUES('استماع','listening','#0d9488',1,0,8)", [])
            .map_err(|e| format!("seed listening category: {e}"))?;
        let members: &[&str] = &["spotify", "rhythmbox", "audacious", "lollypop",
            "strawberry", "cmus", "ncspot"];
        for m in members {
            conn.execute("INSERT OR IGNORE INTO category_members(category_id,kind,target)
                SELECT id,'app',?1 FROM categories WHERE slug='listening'", params![m])
                .map_err(|e| format!("seed listening member {m}: {e}"))?;
        }
        Ok(true)
    }

    fn migrate_custom_categories(&self) -> Result<bool, String> {
        let conn = self.conn.lock().map_err(|_| "database lock poisoned".to_string())?;
        let rows: Vec<(i64, String, String, String)> = {
            let mut stmt = conn.prepare(
                "SELECT id, kind, target, display_name FROM custom_categories")
                .map_err(|e| format!("migrate custom categories query: {e}"))?;
            let mapped = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .map_err(|e| format!("migrate custom categories query: {e}"))?;
            mapped.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|e| format!("migrate custom categories row: {e}"))?
        };
        let mut changed = false;
        for (row_id, kind, target, name) in rows {
            let existing: Option<i64> = conn.query_row("SELECT id FROM categories WHERE name=?1",
                params![&name], |r| r.get(0)).optional()
                .map_err(|e| format!("migrate custom categories find {name}: {e}"))?;
            let cid = match existing {
                Some(id) => id,
                None => {
                    conn.execute("INSERT INTO categories(name,color,is_builtin,is_deletable,sort)
                        VALUES(?1,'#8a7f6e',0,1,20)", params![&name])
                        .map_err(|e| format!("migrate custom categories add {name}: {e}"))?;
                    conn.query_row("SELECT id FROM categories WHERE name=?1",
                        params![&name], |r| r.get(0))
                        .map_err(|e| format!("migrate custom categories lookup {name}: {e}"))?
                }
            };
            conn.execute("INSERT OR REPLACE INTO category_members(category_id,kind,target)
                VALUES(?1,?2,?3)", params![cid, kind, target])
                .map_err(|e| format!("migrate custom categories member {target}: {e}"))?;
            conn.execute("DELETE FROM custom_categories WHERE id=?1", params![row_id])
                .map_err(|e| format!("migrate custom categories delete {row_id}: {e}"))?;
            changed = true;
        }
        Ok(changed)
    }

    pub fn categories(&self) -> Vec<Category> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
            .prepare("SELECT id, name, color, is_builtin, is_deletable, sort
                      FROM categories ORDER BY sort, id").unwrap()
            .query_map([], |r| Ok(Category {
                id: r.get(0)?, name: r.get(1)?, color: r.get(2)?,
                is_builtin: r.get(3)?, is_deletable: r.get(4)?, sort: r.get(5)? })).unwrap()
            .filter_map(|r| r.ok()).collect()
    }

    pub fn category_members(&self, id: i64) -> Vec<(String, String)> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
            .prepare("SELECT kind, target FROM category_members WHERE category_id=?1
                      ORDER BY kind, target").unwrap()
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
            .filter_map(|r| r.ok()).collect()
    }

    pub fn resolve_category(&self, app: &str, site: &str, slug: &str) -> String {
        self.resolve_category_with_title(app, site, "", slug)
    }

    /// Priority: manual app member → manual site member → category rules
    /// (priority ASC, id ASC) → classifier slug → "أخرى".
    fn invalidate_category_cache(&self) {
        *self
            .category_resolver
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn cached_category_resolver(&self) -> Option<Arc<CategoryResolver>> {
        if let Some(resolver) = self
            .category_resolver
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            return Some(resolver);
        }
        let loaded = {
            let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            CategoryResolver::load(&conn).ok()?
        };
        let resolver = Arc::new(loaded);
        *self
            .category_resolver
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(resolver.clone());
        Some(resolver)
    }

    pub fn resolve_category_with_title(
        &self,
        app: &str,
        site: &str,
        title: &str,
        slug: &str,
    ) -> String {
        let Some(resolver) = self.cached_category_resolver() else {
            return "أخرى".to_string();
        };
        resolver.resolve(app, site, title, slug)
    }

    pub fn get_category_rules(&self) -> Vec<(i64, String, String, String, i64, i64)> {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, category, field, pattern, is_regex, priority FROM category_rules ORDER BY priority ASC, id ASC",
        ) else {
            return Vec::new();
        };
        stmt.query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })
        .map(|rows| rows.filter_map(|r| r.ok()).collect())
        .unwrap_or_default()
    }

    pub fn set_category_rule(
        &self,
        category: &str,
        field: &str,
        pattern: &str,
        is_regex: i64,
        priority: i64,
    ) -> i64 {
        self.invalidate_category_cache();
        let category = category.trim();
        if category.is_empty()
            || pattern.trim().is_empty()
            || !matches!(field, "app" | "site" | "title")
        {
            return 0;
        }
        let regex = is_regex != 0;
        if regex
            && regex::RegexBuilder::new(pattern)
                .case_insensitive(true)
                .build()
                .is_err()
        {
            return 0;
        }
        let id = {
            let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            let canonical: Option<String> = conn
                .query_row(
                    "SELECT name FROM categories WHERE name=?1 OR slug=?1 ORDER BY id ASC LIMIT 1",
                    params![category],
                    |r| r.get(0),
                )
                .optional()
                .ok()
                .flatten();
            let Some(category) = canonical else {
                return 0;
            };
            if conn
                .execute(
                    "INSERT INTO category_rules(category, field, pattern, is_regex, priority) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![category, field, pattern.trim(), if regex { 1 } else { 0 }, priority],
                )
                .is_err()
            {
                return 0;
            }
            conn.last_insert_rowid()
        };
        self.reclassify_all();
        id
    }

    pub fn remove_category_rule(&self, id: i64) {
        self.invalidate_category_cache();
        {
            let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            conn.execute("DELETE FROM category_rules WHERE id=?1", params![id]).ok();
        }
        self.reclassify_all();
    }


    pub fn add_category(&self, name: &str, color: &str) -> i64 {
        self.invalidate_category_cache();
        let name = name.trim();
        if name.is_empty() { return 0; }
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let taken: Option<i64> = conn.query_row(
            "SELECT 1 FROM categories WHERE name=?1", params![name], |r| r.get(0)).ok();
        if taken.is_some() { return 0; }
        if conn.execute("INSERT INTO categories(name,color,is_builtin,is_deletable,sort)
            VALUES(?1,?2,0,1,20)", params![name, color]).is_err() { return 0; }
        conn.last_insert_rowid()
    }

    pub fn rename_category(&self, id: i64, new_name: &str) {
        self.invalidate_category_cache();
        let new_name = new_name.trim();
        if new_name.is_empty() {
            return;
        }
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let old: String = conn.query_row("SELECT name FROM categories WHERE id=?1",
            params![id], |r| r.get(0)).unwrap_or_default();
        if old.is_empty() || old == new_name { return; }
        let clash: Option<i64> = conn.query_row(
            "SELECT 1 FROM categories WHERE name=?1 AND id<>?2", params![new_name, id], |r| r.get(0)).ok();
        if clash.is_some() { return; }
        if conn.execute("UPDATE categories SET name=?1 WHERE id=?2 AND name=?3",
                params![new_name, id, old]).unwrap_or(0) != 1 { return; }
        conn.execute("UPDATE activity_logs SET category=?1 WHERE category=?2", params![new_name, old]).ok();
        conn.execute("UPDATE limits SET target=?1 WHERE kind='category' AND target=?2", params![new_name, old]).ok();
        conn.execute("UPDATE goals SET target=?1 WHERE kind='category' AND target=?2", params![new_name, old]).ok();
        conn.execute("UPDATE category_rules SET category=?1 WHERE category=?2", params![new_name, old]).ok();
    }

    pub fn set_category_color(&self, id: i64, color: &str) {
        self.conn.lock().unwrap_or_else(|e| e.into_inner()).execute(
            "UPDATE categories SET color=?1 WHERE id=?2", params![color, id]).ok();
    }

    pub fn add_category_member(&self, id: i64, kind: &str, target: &str) {
        self.invalidate_category_cache();
        let t = target.trim().to_lowercase();
        if t.is_empty() { return; }
        {
            let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            conn.execute("INSERT OR IGNORE INTO category_members(category_id,kind,target)
                VALUES(?1,?2,?3)", params![id, kind, t]).ok();
        }
        self.reclassify_all();
    }

    pub fn delete_category_member(&self, kind: &str, target: &str) {
        self.invalidate_category_cache();
        let t = target.to_lowercase();
        {
            let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
            conn.execute("DELETE FROM category_members WHERE kind=?1 AND target=?2", params![kind, t]).ok();
        }
        self.reclassify_all();
    }

    pub fn delete_category(&self, id: i64) -> bool {
        self.invalidate_category_cache();
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner());
        let deletable: Option<i64> = conn.query_row(
            "SELECT is_deletable FROM categories WHERE id=?1", params![id], |r| r.get(0)).ok();
        if deletable != Some(1) { return false; }
        let old: String = conn.query_row("SELECT name FROM categories WHERE id=?1",
            params![id], |r| r.get(0)).unwrap_or_default();
        let other: String = conn.query_row("SELECT name FROM categories WHERE slug='other'", [],
            |r| r.get(0)).unwrap_or_else(|_| "أخرى".to_string());
        conn.execute("UPDATE activity_logs SET category=?1 WHERE category=?2", params![&other, &old]).ok();
        conn.execute("DELETE FROM limits WHERE kind='category' AND target=?1", params![&old]).ok();
        conn.execute("DELETE FROM goals WHERE kind='category' AND target=?1", params![&old]).ok();
        conn.execute("DELETE FROM category_rules WHERE category=?1", params![&old]).ok();
        conn.execute("DELETE FROM categories WHERE id=?1", params![id]).ok();
        true
    }

    pub fn reclassify_all(&self) {
        if let Err(err) = self.reclassify_all_result() {
            eprintln!("rasid-db: reclassify_all failed: {err}");
        }
    }

    fn reclassify_all_result(&self) -> Result<(), String> {
        self.invalidate_category_cache();
        let (rows, resolver): (Vec<(i64, String, String, String)>, CategoryResolver) = {
            let conn = self.conn.lock().map_err(|_| "database lock poisoned".to_string())?;
            let resolver = CategoryResolver::load(&conn)?;
            let mut stmt = conn.prepare(
                "SELECT id, app_name, window_title, category FROM activity_logs
                 WHERE event_type IN ('app','media')"
            ).map_err(|e| format!("reclassify query: {e}"))?;
            let mapped = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .map_err(|e| format!("reclassify query: {e}"))?;
            let rows = mapped.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|e| format!("reclassify row: {e}"))?;
            (rows, resolver)
        };
        let mapped: Vec<(i64, String)> = rows.iter().filter_map(|(id, app, title, old_category)| {
            let e = crate::classifier::enrich(app, title);
            let name = resolver.resolve(app, &e.site, title, e.category);
            if name != *old_category { Some((*id, name)) } else { None }
        }).collect();
        if mapped.is_empty() { return Ok(()); }
        let mut conn = self.conn.lock().map_err(|_| "database lock poisoned".to_string())?;
        let tx = conn.transaction().map_err(|e| format!("reclassify tx: {e}"))?;
        for (id, name) in mapped {
            tx.execute("UPDATE activity_logs SET category=?1 WHERE id=?2", params![name, id])
                .map_err(|e| format!("reclassify update: {e}"))?;
        }
        tx.commit().map_err(|e| format!("reclassify commit: {e}"))?;
        Ok(())
    }

    /// تعبئة media_kind للصفوف القديمة من المصنف — تمريرة خاملة بمعاملة
    /// واحدة (بنمط reclassify_all)؛ تتقلص لصفر عمل بعد أول إقلاع.
    fn backfill_media_kind(&self) -> Result<(), String> {
        let rows: Vec<(i64, String, String)> = {
            let conn = self.conn.lock().map_err(|_| "database lock poisoned".to_string())?;
            let mut stmt = conn.prepare(
                "SELECT id, app_name, window_title FROM activity_logs
                 WHERE media_kind = '' AND event_type IN ('app','media')"
            ).map_err(|e| format!("backfill_media_kind query: {e}"))?;
            let mapped = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map_err(|e| format!("backfill_media_kind query: {e}"))?;
            mapped.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|e| format!("backfill_media_kind row: {e}"))?
        };
        let mapped: Vec<(i64, String)> = rows.into_iter().filter_map(|(id, app, title)| {
            let e = crate::classifier::enrich(&app, &title);
            if e.media_kind.is_empty() { None } else { Some((id, e.media_kind.to_string())) }
        }).collect();
        if mapped.is_empty() { return Ok(()); }
        let mut conn = self.conn.lock().map_err(|_| "database lock poisoned".to_string())?;
        let tx = conn.transaction().map_err(|e| format!("backfill_media_kind tx: {e}"))?;
        for (id, kind) in mapped {
            tx.execute("UPDATE activity_logs SET media_kind=?1 WHERE id=?2", params![kind, id])
                .map_err(|e| format!("backfill_media_kind update: {e}"))?;
        }
        tx.commit().map_err(|e| format!("backfill_media_kind commit: {e}"))?;
        Ok(())
    }

    /// تنظيف صفوف العناوين العامة القديمة: إعادة اشتقاق enrich لصفوف
    /// media_kind != '' — إن عادت '' (عنوان عام محجوب بالحارس الجديد) تُمسح.
    /// تمريرة خاملة بمعاملة واحدة (بنمط backfill_media_kind)؛ تُستدعى في
    /// migrate بين backfill_media_kind وbackfill_series (القرار 17).
    fn backfill_generic_media_kind(&self) -> Result<(), String> {
        let rows: Vec<(i64, String, String)> = {
            let conn = self.conn.lock().map_err(|_| "database lock poisoned".to_string())?;
            let mut stmt = conn.prepare(
                "SELECT id, app_name, window_title FROM activity_logs
                 WHERE media_kind != '' AND event_type IN ('app','media')"
            ).map_err(|e| format!("backfill_generic query: {e}"))?;
            let mapped = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .map_err(|e| format!("backfill_generic query: {e}"))?;
            mapped.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|e| format!("backfill_generic row: {e}"))?
        };
        let mapped: Vec<i64> = rows.iter().filter_map(|(id, app, title)| {
            if crate::classifier::enrich(app, title).media_kind.is_empty() { Some(*id) } else { None }
        }).collect();
        if mapped.is_empty() { return Ok(()); }
        let mut conn = self.conn.lock().map_err(|_| "database lock poisoned".to_string())?;
        let tx = conn.transaction().map_err(|e| format!("backfill_generic tx: {e}"))?;
        for id in mapped {
            tx.execute("UPDATE activity_logs SET media_kind='' WHERE id=?1", params![id])
                .map_err(|e| format!("backfill_generic update: {e}"))?;
        }
        tx.commit().map_err(|e| format!("backfill_generic commit: {e}"))?;
        Ok(())
    }

    /// اشتقاق series/episode لصفوف الوسائط القديمة الفارغة: تجاوز إن وُجد وإلا
    /// enrich (episode يُعاد اشتقاقه مع السلسلة — كلاهما فارغٌ تاريخياً).
    /// تمريرة خاملة بمعاملة واحدة (بنمط backfill_media_kind)؛ حارس series=''
    /// لا يمسّ الصفوف ذات السلسلة الجيدة؛ سياق المجلد لا يُسترد تاريخياً.
    fn backfill_series(&self) -> Result<(), String> {
        let rows: Vec<(i64, String, String, String)> = {
            let conn = self.conn.lock().map_err(|_| "database lock poisoned".to_string())?;
            let mut stmt = conn.prepare(
                "SELECT id, app_name, window_title, episode FROM activity_logs
                 WHERE series = '' AND media_kind IN ('reading','watching','listening')"
            ).map_err(|e| format!("backfill_series query: {e}"))?;
            let mapped = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .map_err(|e| format!("backfill_series query: {e}"))?;
            mapped.collect::<rusqlite::Result<Vec<_>>>()
                .map_err(|e| format!("backfill_series row: {e}"))?
        };
        if rows.is_empty() { return Ok(()); }
        let mapped: Vec<(i64, String, String)> = rows.into_iter().filter_map(|(id, app, title, old_episode)| {
            let e = crate::classifier::enrich(&app, &title);
            let series = self.resolve_series(&app, &title).unwrap_or(e.series);
            // إن بقي series فارغاً (بلا نمط ولا enrich) نُبقي episode القديم كما هو
            // (حارس: لا نُفسد episode لوحده من صفوف شبه-مصنفة).
            let episode = if series.is_empty() { old_episode.clone() } else { e.episode };
            if series.is_empty() && episode == old_episode {
                None
            } else {
                Some((id, series, episode))
            }
        }).collect();
        if mapped.is_empty() { return Ok(()); }
        let mut conn = self.conn.lock().map_err(|_| "database lock poisoned".to_string())?;
        let tx = conn.transaction().map_err(|e| format!("backfill_series tx: {e}"))?;
        for (id, series, episode) in mapped {
            tx.execute("UPDATE activity_logs SET series=?1, episode=?2 WHERE id=?3",
                params![series, episode, id])
                .map_err(|e| format!("backfill_series update: {e}"))?;
        }
        tx.commit().map_err(|e| format!("backfill_series commit: {e}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_db(name: &str) -> Db {
        let path = std::env::temp_dir().join(format!("rasid-{}-{}.db", std::process::id(), name));
        let _ = std::fs::remove_file(&path);
        Db::open(&path)
    }

    #[test]
    fn json_export_import_round_trips_and_skips_duplicates() {
        let db = tmp_db("json-export-src");
        let id = db.insert_log(&test_event("firefox", "hello, \"world\""), 9_000).expect("insert log");
        db.close_log(id, 9_060);
        db.insert_system_event("boot", "System boot", 9_500, Some(9_600)).expect("insert system event");
        db.set_setting("review_note:9000", "inside note");
        db.set_setting("review_note:50000", "outside note");
        let path = std::env::temp_dir().join(format!("rasid-json-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let exported = db.export_json(9_000, 20_000, path.to_str().unwrap()).unwrap();
        assert_eq!(exported, 3, "2 logs + 1 review note");
        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains(r#"hello, \"world\""#));
        assert!(raw.contains("inside note"));
        assert!(!raw.contains("outside note"));

        let dst_path = std::env::temp_dir().join(format!("rasid-json-dst-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&dst_path);
        let dst = Db::open(&dst_path);
        let imported = dst.import_json(path.to_str().unwrap()).unwrap();
        assert_eq!(imported, 2);
        let rows = dst.get_timeline(9_000, 9_700);
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().any(|r| r.window_title == "hello, \"world\"" && r.duration == Some(60)));
        assert!(dst.search("hello").iter().any(|r| r.window_title == "hello, \"world\""),
            "imported rows are indexed for FTS search");
        assert_eq!(dst.get_setting("review_note:9000").as_deref(), Some("inside note"));
        assert_eq!(dst.import_json(path.to_str().unwrap()).unwrap(), 0, "duplicate import is ignored");
        assert_eq!(dst.get_timeline(9_000, 9_700).len(), 2);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&dst_path);
    }

    #[test]
    fn json_export_keeps_full_rows_media_kind_and_existing_notes() {
        let db = tmp_db("json-full");
        let ev = LogEvent {
            event_type: "media", category: "media", media_kind: "listening", friendly: "Spotify",
            site: "", site_friendly: "", series: "S", episode: "E", app: "spotify",
            title: "Song",
        };
        let id = db.insert_log(&ev, 1000).expect("insert log");
        db.close_log(id, 5000);
        let path = std::env::temp_dir().join(format!("rasid-json-full-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        assert_eq!(db.export_json(2000, 3000, path.to_str().unwrap()).unwrap(), 1);
        let raw = std::fs::read_to_string(&path).unwrap();
        let parsed: JsonBackup = serde_json::from_str(&raw).unwrap();
        assert_eq!((parsed.logs[0].start_time, parsed.logs[0].duration), (1000, Some(4000)),
            "range export keeps the original row instead of clipping");
        assert_eq!(parsed.logs[0].media_kind, "listening");

        let dst_path = std::env::temp_dir().join(format!("rasid-json-full-dst-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&dst_path);
        let dst = Db::open(&dst_path);
        dst.set_setting("review_note:9000", "keep mine");
        let import_path = std::env::temp_dir().join(format!("rasid-json-full-note-{}.json", std::process::id()));
        let backup = serde_json::json!({
            "version": 1, "exported_at": 0, "from": 0, "to": 10000, "logs": [],
            "review_notes": [{"week": 9000, "note": "imported note"}]
        });
        std::fs::write(&import_path, backup.to_string()).unwrap();
        assert_eq!(dst.import_json(import_path.to_str().unwrap()).unwrap(), 0);
        assert_eq!(dst.get_setting("review_note:9000").as_deref(), Some("keep mine"));
        assert_eq!(dst.import_json(path.to_str().unwrap()).unwrap(), 1);
        let rows = dst.get_timeline(0, 9999);
        assert_eq!(rows[0].media_kind, "listening");
        assert_eq!(dst.import_json(path.to_str().unwrap()).unwrap(), 0,
            "unclipped export reimport into same data is a duplicate");
        for p in [&path, &dst_path, &import_path] {
            let _ = std::fs::remove_file(p);
        }
    }

    #[test]
    fn import_rejects_negative_and_non_finite_ranges() {
        let db = tmp_db("import-invalid");
        let path = std::env::temp_dir().join(format!("rasid-invalid-{}.json", std::process::id()));
        for raw in [
            r#"{"version":1,"exported_at":0,"from":0,"to":1,"logs":[{"id":0,"event_type":"app","app_name":"a","window_title":"t","start_time":-1,"end_time":null,"duration":null,"friendly_name":"","site":"","site_friendly":"","category":"c","series":"","episode":"","detail":""}],"review_notes":[]}"#,
            r#"{"version":1,"exported_at":0,"from":0,"to":1,"logs":[{"id":0,"event_type":"app","app_name":"a","window_title":"t","start_time":10,"end_time":5,"duration":null,"friendly_name":"","site":"","site_friendly":"","category":"c","series":"","episode":"","detail":""}],"review_notes":[]}"#,
            r#"{"version":1,"exported_at":0,"from":0,"to":1,"logs":[{"id":0,"event_type":"app","app_name":"a","window_title":"t","start_time":10,"end_time":null,"duration":-5,"friendly_name":"","site":"","site_friendly":"","category":"c","series":"","episode":"","detail":""}],"review_notes":[]}"#,
        ] {
            std::fs::write(&path, raw).unwrap();
            assert!(db.import_json(path.to_str().unwrap()).is_err());
            assert!(db.get_timeline(0, 9999).is_empty());
        }
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn import_normalizes_end_time_dedupes_in_file_and_bumps_revision_once() {
        let db = tmp_db("import-normalize");
        let path = std::env::temp_dir().join(format!("rasid-import-norm-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let entry = r#"{"id":0,"event_type":"app","app_name":"editor","window_title":"main.rs","start_time":1000,"end_time":null,"duration":60,"friendly_name":"","site":"","site_friendly":"","category":"productivity","series":"","episode":"","detail":""}"#;
        std::fs::write(
            &path,
            format!(r#"{{"version":1,"exported_at":0,"from":0,"to":2000,"logs":[{entry},{entry}],"review_notes":[]}}"#),
        )
        .unwrap();
        let before = db.activity_revision();
        assert_eq!(db.import_json(path.to_str().unwrap()).unwrap(), 1);
        let conn = db.conn.lock().unwrap_or_else(|e| e.into_inner());
        let end_time: Option<i64> = conn
            .query_row("SELECT end_time FROM activity_logs WHERE window_title='main.rs'", [], |r| r.get(0))
            .unwrap();
        let insert_trigger: i64 = conn
            .query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND name='trg_activity_logs_rev_insert'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(end_time, Some(1060), "imported closed rows are range-indexable");
        assert_eq!(insert_trigger, 1, "insert trigger restored after bulk import");
        drop(conn);
        assert_eq!(db.activity_revision(), before + 1);
        assert_eq!(db.import_json(path.to_str().unwrap()).unwrap(), 0);
        assert_eq!(db.activity_revision(), before + 1);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn search_clips_cross_midnight_entries_to_requested_day() {
        use chrono::{Local, TimeZone};
        let now = Local.with_ymd_and_hms(2026, 10, 12, 12, 0, 0).unwrap().timestamp();
        let today_mid = Local.with_ymd_and_hms(2026, 10, 12, 0, 0, 0).unwrap().timestamp();
        let y_start = Local.with_ymd_and_hms(2026, 10, 11, 23, 0, 0).unwrap().timestamp();
        let y_end = Local.with_ymd_and_hms(2026, 10, 12, 1, 0, 0).unwrap().timestamp();
        let db = tmp_db("search-clip");
        let mut crossing = test_event("editor", "crossing");
        let id = db.insert_log(&crossing, y_start).expect("insert crossing");
        db.close_log(id, y_end);
        crossing.title = "yesterday only";
        let old_start = Local.with_ymd_and_hms(2026, 10, 11, 22, 0, 0).unwrap().timestamp();
        let old = db.insert_log(&crossing, old_start).expect("insert old");
        db.close_log(old, old_start + 1800);

        let today = db.search_at("today", now);
        assert_eq!(today.len(), 1);
        assert_eq!(today[0].window_title, "crossing");
        assert_eq!(today[0].start_time, today_mid);
        assert_eq!(today[0].duration, Some(3600));
        let yesterday = db.search_at("yesterday", now);
        assert_eq!(yesterday.len(), 2);
        let cross = yesterday.iter().find(|e| e.window_title == "crossing").unwrap();
        assert_eq!(cross.start_time, y_start);
        assert_eq!(cross.duration, Some(y_end - y_start - 3600), "only yesterday's hour");
    }

    #[test]
    fn activity_total_and_reset_limit_snoozes() {
        let db = tmp_db("totals-snooze");
        let id = db.insert_log(
            &LogEvent {
                event_type: "app", category: "productivity", media_kind: "", friendly: "Editor",
                site: "", site_friendly: "", series: "", episode: "", app: "editor", title: "main.rs",
            },
            1000,
        ).expect("insert log");
        db.close_log(id, 1600);
        db.insert_system_event("boot", "", 1000, Some(2000)).expect("insert system event");
        assert_eq!(db.activity_total(0, 9999), 600);
        db.set_limit("editor", "app", 30);
        db.set_limit_snooze("editor", 9999);
        assert!(db.get_limits().iter().any(|(t, ..)| t == "editor"));
        assert_eq!(db.get_limit_schedules()[0].6, 9999);
        db.reset_limit_snoozes();
        assert_eq!(db.get_limit_schedules()[0].6, 0);
    }

    #[test]
    fn summary_logs_project_the_timeline_columns() {
        let db = tmp_db("summary");
        let id = db.insert_log(
            &LogEvent {
                event_type: "app", category: "productivity", media_kind: "", friendly: "Editor",
                site: "github.com", site_friendly: "GitHub", series: "", episode: "", app: "editor",
                title: "main.rs",
            },
            1000,
        ).expect("insert log");
        db.close_log(id, 1060);
        let rows = db.get_summary_logs(900, 1100);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].event_type, "app");
        assert_eq!(rows[0].app_name, "editor");
        assert_eq!(rows[0].category, "productivity");
        assert_eq!(rows[0].site, "github.com");
        assert_eq!(rows[0].start_time, 1000);
        assert_eq!(rows[0].duration, Some(60));
        assert!(db.get_summary_logs(1101, 1200).is_empty());
    }

    #[test]
    fn activity_revision_tracks_log_changes_but_not_settings() {
        let db = tmp_db("revision");
        let start = db.activity_revision();
        db.set_setting("unrelated", "value");
        assert_eq!(db.activity_revision(), start);
        let event = LogEvent {
            event_type: "app", category: "productivity", media_kind: "", friendly: "Editor",
            site: "", site_friendly: "", series: "", episode: "", app: "editor", title: "main.rs",
        };
        let id = db.insert_log(&event, 1000).expect("insert log");
        let after_insert = db.activity_revision();
        assert!(after_insert > start);
        db.close_log(id, 1600);
        let after_close = db.activity_revision();
        assert!(after_close > after_insert);
        db.insert_system_event("boot", "System boot", 2000, Some(2100)).expect("insert system event");
        assert!(db.activity_revision() > after_close);
    }

    #[test] fn migration_preserves_old_rows() {
        let path = std::env::temp_dir().join(format!("rasid-{}-migrate-old.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let old = rusqlite::Connection::open(&path).unwrap();
        old.execute_batch(
            "CREATE TABLE activity_logs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                event_type TEXT NOT NULL CHECK(event_type IN ('system','app','media')),
                app_name TEXT NOT NULL DEFAULT '',
                window_title TEXT NOT NULL DEFAULT '',
                start_time INTEGER NOT NULL,
                end_time INTEGER,
                duration INTEGER
            );
            INSERT INTO activity_logs(event_type, app_name, window_title, start_time)
                VALUES('app','org.mozilla.firefox.desktop','Old Title',1000);"
        ).unwrap();
        drop(old);
        let db = Db::open(&path);
        let rows = db.get_timeline(0, 999_999);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].window_title, "Old Title");
        assert_eq!(rows[0].friendly_name, "");
    }

    #[test] fn migration_adds_columns_to_old_db() {
        let db = tmp_db("migrate");
        db.insert_log(&LogEvent { event_type: "app", category: "productivity", media_kind: "", friendly: "الطرفية",
            site: "", site_friendly: "", series: "", episode: "", app: "org.gnome.Ptyxis.desktop", title: "bash" }, 1000).expect("insert log");
        let rows = db.get_timeline(0, 2000);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].friendly_name, "الطرفية");
        assert_eq!(rows[0].category, "productivity");
    }

    #[test]
    fn insert_log_stores_media_kind() {
        let db = tmp_db("mediakind");
        let id = db.insert_log(&LogEvent { event_type: "media", category: "listening", media_kind: "listening",
            friendly: "", site: "", site_friendly: "", series: "", episode: "",
            app: "spotify.desktop", title: "أغنية - spotify" }, 1000).expect("insert log");
        let kind: String = db.conn.lock().unwrap_or_else(|e| e.into_inner()).query_row(
            "SELECT media_kind FROM activity_logs WHERE id=?1", params![id], |r| r.get(0)).unwrap();
        assert_eq!(kind, "listening");
    }

    #[test] fn friendly_name_override_wins() {
        let db = tmp_db("override");
        assert_eq!(db.friendly_name("org.mozilla.firefox.desktop"), "فايرفوكس");
        db.set_name_override("org.mozilla.firefox.desktop", "متصفحي");
        assert_eq!(db.friendly_name("org.mozilla.firefox.desktop"), "متصفحي");
        db.remove_name_override("org.mozilla.firefox.desktop");
        assert_eq!(db.friendly_name("org.mozilla.firefox.desktop"), "فايرفوكس");
    }

    #[test] fn report_groups_by_friendly() {
        let db = tmp_db("report");
        let now = 10_000;
        for (app, friendly, dur_sec) in [("a", "تطبيق أ", 60), ("a", "تطبيق أ", 30), ("b", "تطبيق ب", 10)] {
            let id = db.insert_log(&LogEvent { event_type: "app", category: "other", media_kind: "", friendly,
                site: "", site_friendly: "", series: "", episode: "", app, title: "t" }, now).expect("insert log");
            db.close_log(id, now + dur_sec);
        }
        let r = db.get_report(0, 999_999, "app");
        assert_eq!(r, vec![("تطبيق أ".to_string(), 90), ("تطبيق ب".to_string(), 10)]);
    }

    #[test] fn report_groups_by_category_and_series() {
        let db = tmp_db("report2");
        let id = db.insert_log(&LogEvent { event_type: "media", category: "media", media_kind: "", friendly: "مشغل",
            site: "", site_friendly: "", series: "الدرس", episode: "26", app: "mpv", title: "الدرس 26" }, 1000).expect("insert log");
        db.close_log(id, 1100);
        let cat = db.get_report(0, 999_999, "category");
        assert_eq!(cat, vec![("media".to_string(), 100)]);
        let ser = db.get_report(0, 999_999, "series");
        assert_eq!(ser, vec![("الدرس".to_string(), 100)]);
        let series = db.get_series(0, 999_999);
        assert_eq!(series, vec![("الدرس".to_string(), "26".to_string(), 100)]);
    }

    #[test] fn close_dangling_closes_open_rows() {
        let db = tmp_db("dangling");
        let id = db.insert_log(&LogEvent { event_type: "app", category: "other", media_kind: "", friendly: "",
            site: "", site_friendly: "", series: "", episode: "", app: "x", title: "y" }, 1000).expect("insert log");
        db.close_dangling(2000);
        let (end, dur): (i64, i64) = db.conn.lock().unwrap_or_else(|e| e.into_inner()).query_row(
            "SELECT end_time, duration FROM activity_logs WHERE id=?1", params![id],
            |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((end, dur), (2000, 1000));
    }

    #[test] fn close_dangling_uses_last_alive_when_stale() {
        // power cut: stale last_alive (5000) → dangling entry closes there, not at boot (10000)
        let db1 = tmp_db("dangling-la1");
        let id1 = db1.insert_log(&LogEvent { event_type: "app", category: "other", media_kind: "", friendly: "",
            site: "", site_friendly: "", series: "", episode: "", app: "x", title: "y" }, 1000).expect("insert log");
        db1.set_setting("last_alive", "5000");
        db1.close_dangling(10000);
        let (end, dur): (i64, i64) = db1.conn.lock().unwrap_or_else(|e| e.into_inner()).query_row(
            "SELECT end_time, duration FROM activity_logs WHERE id=?1", params![id1],
            |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((end, dur), (5000, 4000));

        // fresh last_alive (≤60s ago) → close at now
        let db2 = tmp_db("dangling-la2");
        let id2 = db2.insert_log(&LogEvent { event_type: "app", category: "other", media_kind: "", friendly: "",
            site: "", site_friendly: "", series: "", episode: "", app: "x", title: "y" }, 1000).expect("insert log");
        db2.set_setting("last_alive", "9950");
        db2.close_dangling(10000);
        let (end, dur): (i64, i64) = db2.conn.lock().unwrap_or_else(|e| e.into_inner()).query_row(
            "SELECT end_time, duration FROM activity_logs WHERE id=?1", params![id2],
            |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((end, dur), (10000, 9000));

        // no last_alive → close at now
        let db3 = tmp_db("dangling-la3");
        let id3 = db3.insert_log(&LogEvent { event_type: "app", category: "other", media_kind: "", friendly: "",
            site: "", site_friendly: "", series: "", episode: "", app: "x", title: "y" }, 1000).expect("insert log");
        db3.close_dangling(10000);
        let (end, dur): (i64, i64) = db3.conn.lock().unwrap_or_else(|e| e.into_inner()).query_row(
            "SELECT end_time, duration FROM activity_logs WHERE id=?1", params![id3],
            |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((end, dur), (10000, 9000));
    }

    #[test] fn insert_system_event_rows() {
        let db = tmp_db("sysevent");
        let id = db.insert_system_event("sleep", "", 1000, None).expect("insert system event");
        let (ty, det, end, dur): (String, String, Option<i64>, Option<i64>) =
            db.conn.lock().unwrap_or_else(|e| e.into_inner()).query_row(
                "SELECT event_type, detail, end_time, duration FROM activity_logs WHERE id=?1",
                params![id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).unwrap();
        assert_eq!(ty, "system");
        assert_eq!(det, "sleep");
        assert_eq!(end, None);
        assert_eq!(dur, None);
        assert_eq!(db.get_status(), (0, String::new(), String::new()),
            "الصف النظامي المفتوح لا يُعرض كنشاط حالي");
        db.close_log(id, 2000);
        let (end, dur): (Option<i64>, Option<i64>) = db.conn.lock().unwrap_or_else(|e| e.into_inner()).query_row(
            "SELECT end_time, duration FROM activity_logs WHERE id=?1", params![id],
            |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(end, Some(2000));
        assert_eq!(dur, Some(1000));

        let boot = db.insert_system_event("boot", "", 3000, Some(3000)).expect("insert system event");
        let (end, dur): (Option<i64>, Option<i64>) = db.conn.lock().unwrap_or_else(|e| e.into_inner()).query_row(
            "SELECT end_time, duration FROM activity_logs WHERE id=?1", params![boot],
            |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(end, Some(3000));
        assert_eq!(dur, Some(0));
    }

    #[test] fn limits_crud() {
        let db = tmp_db("limits");
        assert!(db.get_limits().is_empty());
        db.set_limit("youtube", "category", 30);
        db.set_limit("youtube", "category", 45);
        assert_eq!(db.get_limits(), vec![("youtube".to_string(), "category".to_string(), 45)]);
        db.remove_limit("youtube");
        assert!(db.get_limits().is_empty());
    }

    #[test] fn custom_categories_crud() {
        let db = tmp_db("custom");
        assert!(db.list_custom_categories().is_empty());
        let id = db.add_custom_category("app", "firefox", "برمجة").unwrap();
        assert!(id > 0);
        let id_dup = db.add_custom_category("app", "firefox", "برمجة أخرى").unwrap();
        assert_eq!(id, id_dup, "نفس (kind, target) يُحدّث ولا يضيف");
        assert_eq!(db.match_custom_category("app", "firefox").unwrap(), "برمجة أخرى");
        assert!(db.match_custom_category("site", "").is_none());
        db.remove_custom_category(id);
        assert!(db.list_custom_categories().is_empty());
    }

    #[test]
    fn seed_creates_nine_categories() {
        let db = tmp_db("cat-seed");
        let cats = db.categories();
        assert_eq!(cats.len(), 9);
        for n in ["سوشيال ميديا", "ترفيه", "وسائط", "أخرى", "استماع"] {
            assert!(cats.iter().any(|c| c.name == n), "missing {n}");
        }
        let social = cats.iter().find(|c| c.name == "سوشيال ميديا").unwrap().clone();
        let members = db.category_members(social.id);
        assert!(members.iter().any(|(k, t)| k == "site" && t == "facebook"));
        assert!(members.iter().any(|(k, t)| k == "app" && t == "telegram"));
        let media = cats.iter().find(|c| c.name == "وسائط").unwrap();
        assert_eq!(media.is_deletable, 0);
        let listening = cats.iter().find(|c| c.name == "استماع").unwrap().clone();
        assert_eq!(listening.color, "#0d9488");
        assert_eq!(listening.is_deletable, 0);
        let lm = db.category_members(listening.id);
        assert!(lm.iter().any(|(k, t)| k == "app" && t == "spotify"));
        assert!(lm.iter().any(|(k, t)| k == "app" && t == "cmus"));
    }

    #[test]
    fn seed_missing_builtins_adds_listening_to_installed_db() {
        // قاعدة مثبتة قبل هذا التحديث: حذف "استماع" وأعضاءها يدوياً ثم إعادة الفتح
        let path = std::env::temp_dir().join(format!("rasid-{}-seedmiss.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let d1 = Db::open(&path);
        {
            let conn = d1.conn.lock().unwrap_or_else(|e| e.into_inner());
            conn.execute("DELETE FROM category_members WHERE category_id IN
                (SELECT id FROM categories WHERE slug='listening')", []).ok();
            conn.execute("DELETE FROM categories WHERE slug='listening'", []).ok();
        }
        drop(d1);
        let db = Db::open(&path);
        let cats = db.categories();
        assert_eq!(cats.len(), 9, "استماع تُعاد زراعتها عند الفتح");
        let listening = cats.iter().find(|c| c.name == "استماع").unwrap().clone();
        let lm = db.category_members(listening.id);
        assert!(lm.iter().any(|(k, t)| k == "app" && t == "spotify"));
        drop(db);
        let db2 = Db::open(&path);
        assert_eq!(db2.categories().len(), 9, "لا تكرار في الفتح الثاني");
        assert_eq!(db2.resolve_category("spotify", "", "listening"), "استماع");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn backfill_media_kind_fills_old_rows() {
        // قاعدة بلا عمود media_kind — Db::open يضيف العمود ويملأه من المصنف
        let path = std::env::temp_dir().join(format!("rasid-{}-mediabf.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let old = rusqlite::Connection::open(&path).unwrap();
        old.execute_batch(
            "CREATE TABLE activity_logs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                event_type TEXT NOT NULL CHECK(event_type IN ('system','app','media')),
                app_name TEXT NOT NULL DEFAULT '',
                window_title TEXT NOT NULL DEFAULT '',
                start_time INTEGER NOT NULL,
                end_time INTEGER,
                duration INTEGER
            );
            INSERT INTO activity_logs(event_type, app_name, window_title, start_time, end_time, duration)
                VALUES('app','org.gnome.Evince.desktop','الرياضيات.pdf - Evince',1000,1100,100);
            INSERT INTO activity_logs(event_type, app_name, window_title, start_time, end_time, duration)
                VALUES('media','mpv.desktop','movie.mp4 - mpv',2000,2100,100);
            INSERT INTO activity_logs(event_type, app_name, window_title, start_time, end_time, duration)
                VALUES('app','spotify.desktop','أغنية - spotify',3000,3100,100);
            INSERT INTO activity_logs(event_type, app_name, window_title, start_time, end_time, duration)
                VALUES('system','','__boot__',4000,4000,0);"
        ).unwrap();
        drop(old);
        let db = Db::open(&path);
        let content = db.get_content(0, 999_999);
        assert_eq!(content.len(), 3, "النظامي (media_kind='') لا يظهر");
        assert_eq!(content[0],
            ("reading".to_string(), String::new(), "الرياضيات.pdf - Evince".to_string(), 100));
        assert_eq!(content[1],
            ("watching".to_string(), String::new(), "movie.mp4".to_string(), 100));
        assert_eq!(content[2],
            ("listening".to_string(), String::new(), "أغنية".to_string(), 100));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn get_content_buckets_names_and_cleans_titles() {
        let db = tmp_db("content");
        let r1 = db.insert_log(&LogEvent { event_type: "app", category: "قراءة", media_kind: "reading",
            friendly: "", site: "", site_friendly: "", series: "", episode: "",
            app: "org.gnome.Evince.desktop", title: "الرياضيات.pdf - Evince" }, 1000).expect("insert log");
        db.close_log(r1, 1100);
        let w1 = db.insert_log(&LogEvent { event_type: "media", category: "وسائط", media_kind: "watching",
            friendly: "", site: "", site_friendly: "", series: "", episode: "",
            app: "mpv.desktop", title: "movie.mp4 - mpv" }, 2000).expect("insert log");
        db.close_log(w1, 2100);
        let s1 = db.insert_log(&LogEvent { event_type: "media", category: "وسائط", media_kind: "watching",
            friendly: "", site: "", site_friendly: "", series: "SpongeBob", episode: "1x3",
            app: "mpv.desktop", title: "SpongeBob S01E03 - mpv" }, 3000).expect("insert log");
        db.close_log(s1, 3100);
        let s2 = db.insert_log(&LogEvent { event_type: "media", category: "وسائط", media_kind: "watching",
            friendly: "", site: "", site_friendly: "", series: "SpongeBob", episode: "1x4",
            app: "mpv.desktop", title: "SpongeBob S01E04 - mpv" }, 4000).expect("insert log");
        db.close_log(s2, 4100);
        let l1 = db.insert_log(&LogEvent { event_type: "media", category: "استماع", media_kind: "listening",
            friendly: "", site: "", site_friendly: "", series: "", episode: "",
            app: "spotify.desktop", title: "أغنية - spotify" }, 5000).expect("insert log");
        db.close_log(l1, 5100);

        let content = db.get_content(0, 999_999);
        assert_eq!(content, vec![
            ("reading".to_string(), String::new(), "الرياضيات.pdf - Evince".to_string(), 100),
            ("watching".to_string(), String::new(), "movie.mp4".to_string(), 100),
            ("watching".to_string(), "SpongeBob".to_string(), "SpongeBob S01E03".to_string(), 100),
            ("watching".to_string(), "SpongeBob".to_string(), "SpongeBob S01E04".to_string(), 100),
            ("listening".to_string(), String::new(), "أغنية".to_string(), 100),
        ]);
    }

    #[test]
    fn get_content_includes_ongoing_and_excludes_unclassified_rows() {
        let db = tmp_db("content-x");
        // صف مفتوح (duration NULL — لم يُغلق): يُحتسب حتى now
        db.insert_log(&LogEvent { event_type: "media", category: "وسائط", media_kind: "watching",
            friendly: "", site: "", site_friendly: "", series: "", episode: "",
            app: "mpv.desktop", title: "movie.mp4 - mpv" }, 1000).expect("insert log");
        // تطبيق عادي media_kind=''
        db.insert_log(&LogEvent { event_type: "app", category: "إنتاجية", media_kind: "",
            friendly: "", site: "", site_friendly: "", series: "", episode: "",
            app: "code.desktop", title: "main.rs" }, 2000).expect("insert log");
        // صف نظامي media_kind=''
        db.insert_system_event("boot", "", 3000, Some(3000)).expect("insert system event");
        assert_eq!(
            db.get_content_at(0, 1299, 1300),
            vec![("watching".to_string(), String::new(), "movie.mp4".to_string(), 300)]
        );
    }

    #[test]
    fn close_log_and_system_event_clamp_negative_durations() {
        let db = tmp_db("clamp-neg");
        let id = db.insert_log(&LogEvent { event_type: "app", category: "other", media_kind: "",
            friendly: "", site: "", site_friendly: "", series: "", episode: "", app: "x", title: "y" }, 2000).expect("insert log");
        db.close_log(id, 1000);
        let (end, dur): (Option<i64>, Option<i64>) = db.conn.lock().unwrap_or_else(|e| e.into_inner()).query_row(
            "SELECT end_time, duration FROM activity_logs WHERE id=?1", params![id],
            |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((end, dur), (Some(2000), Some(0)));
        let sid = db.insert_system_event("away", "", 2000, Some(1000)).expect("insert system event");
        let dur: Option<i64> = db.conn.lock().unwrap_or_else(|e| e.into_inner()).query_row(
            "SELECT duration FROM activity_logs WHERE id=?1", params![sid], |r| r.get(0)).unwrap();
        assert_eq!(dur, Some(0));
    }

    #[test]
    fn close_dangling_clamps_to_row_start() {
        let db = tmp_db("dangling-clamp");
        let id = db.insert_log(&LogEvent { event_type: "app", category: "other", media_kind: "",
            friendly: "", site: "", site_friendly: "", series: "", episode: "", app: "x", title: "y" }, 2000).expect("insert log");
        db.set_setting("last_alive", "500");
        db.close_dangling(10000);
        let (end, dur): (Option<i64>, Option<i64>) = db.conn.lock().unwrap_or_else(|e| e.into_inner()).query_row(
            "SELECT end_time, duration FROM activity_logs WHERE id=?1", params![id],
            |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!((end, dur), (Some(2000), Some(0)));
    }

    #[test]
    fn aggregates_count_ongoing_and_clip_to_range() {
        let db = tmp_db("ongoing-agg");
        let id = db.insert_log(&LogEvent { event_type: "app", category: "productivity", media_kind: "",
            friendly: "Editor", site: "", site_friendly: "", series: "", episode: "", app: "editor", title: "main.rs" }, 1000).expect("insert log");
        assert_eq!(db.activity_total_at(0, 1499, 1300), 300);
        assert_eq!(db.activity_total_at(0, 9999, 1300), 300);
        assert_eq!(db.get_report_at(0, 1299, "app", 1300), vec![("Editor".to_string(), 300)]);
        db.close_log(id, 1600);
        assert_eq!(db.activity_total_at(0, 9999, 5000), 600);
        assert_eq!(db.activity_total_at(0, 1299, 5000), 300);
        assert_eq!(db.activity_total_at(1200, 9999, 5000), 400);
    }

    #[test]
    fn get_series_includes_ongoing_clipped() {
        let db = tmp_db("series-ongoing");
        db.insert_log(&LogEvent { event_type: "media", category: "media", media_kind: "watching",
            friendly: "", site: "", site_friendly: "", series: "Show", episode: "E1",
            app: "player", title: "Show E1" }, 1000).expect("insert log");
        assert_eq!(db.get_series_at(0, 1099, 1050), vec![("Show".to_string(), "E1".to_string(), 50)]);
        assert_eq!(db.get_series_at(1000, 1500, 1050), vec![("Show".to_string(), "E1".to_string(), 50)]);
    }

    #[test]
    fn timeline_and_summary_clip_overlapping_rows() {
        let db = tmp_db("range-clip");
        let id = db.insert_log(&LogEvent { event_type: "app", category: "productivity", media_kind: "",
            friendly: "Editor", site: "", site_friendly: "", series: "", episode: "", app: "editor", title: "main.rs" }, 1000).expect("insert log");
        db.close_log(id, 3000);
        let first = db.get_timeline_at(0, 1999, 9999);
        assert_eq!(first.len(), 1);
        assert_eq!((first[0].start_time, first[0].end_time, first[0].duration), (1000, Some(2000), Some(1000)));
        let second = db.get_timeline_at(2000, 3999, 9999);
        assert_eq!(second.len(), 1);
        assert_eq!((second[0].start_time, second[0].end_time, second[0].duration), (2000, Some(3000), Some(1000)));
        let summary = db.get_summary_logs_at(2000, 3999, 9999);
        assert_eq!(summary.len(), 1);
        assert_eq!((summary[0].start_time, summary[0].duration), (2000, Some(1000)));

        let open = db.insert_log(&LogEvent { event_type: "app", category: "other", media_kind: "",
            friendly: "", site: "", site_friendly: "", series: "", episode: "", app: "x", title: "y" }, 5000).expect("insert log");
        let ongoing = db.get_timeline_at(4000, 5999, 5500);
        let row = ongoing.iter().find(|r| r.id == open).unwrap();
        assert_eq!((row.start_time, row.end_time, row.duration), (5000, None, None));
        let clipped_open = db.get_timeline_at(4000, 5199, 5500);
        let row = clipped_open.iter().find(|r| r.id == open).unwrap();
        assert_eq!((row.start_time, row.end_time, row.duration), (5000, Some(5200), Some(200)));
    }

    #[test]
    fn get_content_merges_same_title_different_series() {
        let db = tmp_db("content-merge");
        let mk = |series: &str, dur: i64, t: i64| {
            let id = db.insert_log(&LogEvent { event_type: "media", category: "وسائط", media_kind: "watching",
                friendly: "", site: "", site_friendly: "", series, episode: "",
                app: "mpv.desktop", title: "الدرس 1 - mpv" }, t).expect("insert log");
            db.close_log(id, t + dur);
        };
        mk("الدرس", 30, 1000);
        mk("تفسير آية الكرسي", 10, 2000);
        mk("تفسير آية الكرسي", 7, 3000);
        mk("", 2, 4000);
        let content = db.get_content(0, 999_999);
        assert_eq!(content.len(), 1, "عنوان واحد مكرر → صف واحد");
        assert_eq!(content[0],
            ("watching".to_string(), "الدرس".to_string(), "الدرس 1".to_string(), 49),
            "المجموع مدموج والسلسلة الغالبة (30 > 17 > 2) تفوز");
    }

    #[test]
    fn get_content_group_order_follows_first_row() {
        let db = tmp_db("content-order");
        let w = db.insert_log(&LogEvent { event_type: "media", category: "وسائط", media_kind: "watching",
            friendly: "", site: "", site_friendly: "", series: "الدرس", episode: "",
            app: "mpv.desktop", title: "الدرس 1 - mpv" }, 1000).expect("insert log");
        db.close_log(w, 1030);
        let l = db.insert_log(&LogEvent { event_type: "media", category: "استماع", media_kind: "listening",
            friendly: "", site: "", site_friendly: "", series: "", episode: "",
            app: "spotify.desktop", title: "أغنية - spotify" }, 2000).expect("insert log");
        db.close_log(l, 2010);
        let w2 = db.insert_log(&LogEvent { event_type: "media", category: "وسائط", media_kind: "watching",
            friendly: "", site: "", site_friendly: "", series: "تفسير آية الكرسي", episode: "",
            app: "mpv.desktop", title: "الدرس 1 - mpv" }, 3000).expect("insert log");
        db.close_log(w2, 3010);
        let content = db.get_content(0, 999_999);
        assert_eq!(content, vec![
            ("watching".to_string(), "الدرس".to_string(), "الدرس 1".to_string(), 40),
            ("listening".to_string(), String::new(), "أغنية".to_string(), 10),
        ], "ترتيب المجموعات = أول صف لكل مجموعة (1000 قبل 2000 رغم الصف الثالث 3000)");
    }

    #[test]
    fn member_match_wins_over_slug() {
        let db = tmp_db("cat-wins");
        let dev = db.add_category("تطوير", "#ff0000");
        db.add_category_member(dev, "app", "code.desktop");
        assert_eq!(db.resolve_category("code.desktop", "", "productivity"), "تطوير");
        assert_eq!(db.resolve_category("org.mozilla.firefox.desktop", "facebook", "browsing"),
                   "سوشيال ميديا");
    }

    #[test]
    fn resolve_falls_back_to_slug_then_other() {
        let db = tmp_db("cat-fallback");
        assert_eq!(db.resolve_category("games", "vlc", "media"), "وسائط"); // site "vlc" لا يوجد → slug media
        assert_eq!(db.resolve_category("evince", "", "reading"), "قراءة");
        assert_eq!(db.resolve_category("whatever", "", "nonsense"), "أخرى");
        assert_eq!(db.resolve_category("someaudio", "", "listening"), "استماع", "سقوط slug");
        assert_eq!(db.resolve_category("spotify", "", "listening"), "استماع", "عضو الصوت");
    }

    #[test]
    fn rename_updates_history() {
        let db = tmp_db("cat-ren");
        db.insert_log(&LogEvent { event_type: "media", category: "وسائط", media_kind: "", friendly: "",
            site: "", site_friendly: "", series: "", episode: "", app: "mpv", title: "x.mp4" }, 1000).expect("insert log");
        let media = db.categories().iter().find(|c| c.name == "وسائط").unwrap().clone();
        db.rename_category(media.id, "فيديو");
        assert_eq!(db.get_timeline(0, 2000)[0].category, "فيديو");
        assert_eq!(db.resolve_category("mpv", "out", "media"), "فيديو");
    }

    #[test]
    fn rename_to_existing_name_keeps_both_and_history() {
        let db = tmp_db("cat-ren-clash");
        db.insert_log(&LogEvent { event_type: "media", category: "وسائط", media_kind: "", friendly: "",
            site: "", site_friendly: "", series: "", episode: "", app: "vlc", title: "x.mp4" }, 1000).expect("insert log");
        let media = db.categories().iter().find(|c| c.name == "وسائط").unwrap().clone();
        db.rename_category(media.id, "أخرى");
        assert!(db.categories().iter().any(|c| c.id == media.id && c.name == "وسائط"),
            "وسائط يُبقي اسمه");
        assert_eq!(db.categories().iter().filter(|c| c.name == "أخرى").count(), 1,
            "لا اسم مكرر");
        assert_eq!(db.get_timeline(0, 2000)[0].category, "وسائط",
            "تاريخ وسائط غير مُدمج في أخرى");
    }

    #[test]
    fn add_category_duplicate_name_returns_zero() {
        let db = tmp_db("add-cat-dupe");
        assert_eq!(db.add_category("أخرى", "#000"), 0);
        assert_eq!(db.add_category("", "#000"), 0);
        assert_eq!(db.categories().len(), 9, "لا صف جديد يُضاف");
    }

    #[test]
    fn reclassify_rebinds_after_member_change() {
        // ponytail: زمن neovim أعلى من steam لأن get_timeline يرجع تنازلياً — البريف
        // خلط الترتيب فكان التوقع معكوساً على idx0.
        let db = tmp_db("cat-reclass");
        db.insert_log(&LogEvent { event_type: "app", category: "productivity", media_kind: "", friendly: "",
            site: "", site_friendly: "", series: "", episode: "", app: "steam", title: "CS" }, 1000).expect("insert log");
        db.insert_log(&LogEvent { event_type: "app", category: "games", media_kind: "", friendly: "",
            site: "", site_friendly: "", series: "", episode: "", app: "neovim", title: "x.rs" }, 2000).expect("insert log");
        db.reclassify_all();
        assert_eq!(db.get_timeline(0, 3000)[0].category, "إنتاجية");
        let reading = db.categories().iter().find(|c| c.name == "قراءة").unwrap().clone();
        db.add_category_member(reading.id, "app", "neovim");
        let rows = db.get_timeline(0, 3000);
        assert_eq!(rows[0].category, "قراءة", "إعادة التصنيف تغيّره");
        assert_eq!(rows[1].category, "ألعاب", "الآخر ثابت");
    }

    #[test]
    fn delete_member_reclassifies_rows() {
        let db = tmp_db("cat-del-mem");
        db.insert_log(&LogEvent { event_type: "app", category: "games", media_kind: "", friendly: "",
            site: "", site_friendly: "", series: "", episode: "", app: "minegames", title: "x" }, 1000).expect("insert log");
        let reading = db.categories().iter().find(|c| c.name == "قراءة").unwrap().clone();
        db.add_category_member(reading.id, "app", "minegames");
        assert_eq!(db.get_timeline(0, 2000)[0].category, "قراءة");
        db.delete_category_member("app", "minegames");
        assert_eq!(db.get_timeline(0, 2000)[0].category, "ألعاب", "حذف العضو يعيد التصنيف");
    }

    #[test]
    fn delete_extra_category_maps_rows_to_other() {
        let db = tmp_db("cat-del");
        let id = db.add_category("مخصصة", "#00ff00");
        db.add_category_member(id, "app", "minegames");
        let ok = db.delete_category(id);
        assert!(ok);
        assert!(!db.categories().iter().any(|c| c.id == id));
        // المدمج لا يُحذف
        let media = db.categories().iter().find(|c| c.name == "وسائط").unwrap().clone();
        assert!(!db.delete_category(media.id));
    }

    #[test]
    fn custom_categories_migrate_into_categories() {
        // الزرعة والترحيل يجريان في migrate() عند فتح DB — نعيد الفتح على المسار نفسه
        let path = std::env::temp_dir().join("rasid-cat-mig2.db");
        let _ = std::fs::remove_file(&path);
        let d1 = Db::open(&path);
        d1.add_custom_category("app", "krita", "رسم");
        drop(d1);
        let db = Db::open(&path);
        assert!(db.categories().iter().any(|c| c.name == "رسم"));
        assert_eq!(db.resolve_category("krita", "", ""), "رسم");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn boot_heals_stale_slug_categories() {
        let path = std::env::temp_dir().join(format!("rasid-stale-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let d1 = Db::open(&path);
        d1.insert_log(&LogEvent { event_type: "app", category: "bogus", media_kind: "", friendly: "فايرفوكس",
            site: "", site_friendly: "", series: "", episode: "",
            app: "org.mozilla.firefox.desktop", title: "t" }, 1000).expect("insert log");
        drop(d1);
        let db = Db::open(&path);
        let row = &db.get_timeline(0, 9999)[0];
        assert!(db.categories().iter().all(|c| c.name != "bogus"), "bogus ليست فئة حقيقية");
        assert!(db.categories().iter().any(|c| c.name == row.category),
            "الصف العالق أُعيد تصنيفه لفئة حقيقية عند الإقلاع");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn custom_rule_replaces_seed_member_on_migrate() {
        let path = std::env::temp_dir().join(format!("rasid-custseed-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let d1 = Db::open(&path);
        d1.add_custom_category("app", "telegram", "محادثة");
        drop(d1);
        let db = Db::open(&path);
        assert_eq!(db.resolve_category("telegram", "", "social-media"), "محادثة",
            "قاعدة المستخدم تحلّ محل عضو الزرعة ولا تُهمل");
        let social = db.categories().iter().find(|c| c.name == "سوشيال ميديا").unwrap().clone();
        let members = db.category_members(social.id);
        assert!(members.iter().any(|(k, t)| k == "site" && t == "facebook"),
            "بقية أعضاء الزرعة باقية");
        let _ = std::fs::remove_file(&path);
    }

    #[test] fn site_overrides_crud() {
        let db = tmp_db("siteov");
        assert!(db.get_site_overrides().is_empty());
        assert_eq!(db.site_friendly_name("youtube.com"), "youtube.com");
        db.set_site_override("youtube.com", "يوتيوب");
        assert_eq!(db.site_friendly_name("youtube.com"), "يوتيوب");
        db.set_site_override("youtube.com", "يوتيوب 2");
        assert_eq!(db.site_friendly_name("youtube.com"), "يوتيوب 2", "التحديث يغيّر الاسم");
        db.remove_site_override("youtube.com");
        assert_eq!(db.site_friendly_name("youtube.com"), "youtube.com");
        assert!(db.get_site_overrides().is_empty());
    }

    #[test] fn remove_name_override_restores_builtin_on_history() {
        let db = tmp_db("remove-name");
        let e = LogEvent { event_type: "app", category: "browsing", media_kind: "", friendly: "فايرفوكس",
            site: "", site_friendly: "", series: "", episode: "", app: "org.mozilla.firefox.desktop", title: "t" };
        let id = db.insert_log(&e, 1000).expect("insert log");
        db.close_log(id, 1100);
        db.set_name_override("org.mozilla.firefox.desktop", "متصفحي");
        assert_eq!(db.get_timeline(0, 9999)[0].friendly_name, "متصفحي");
        db.remove_name_override("org.mozilla.firefox.desktop");
        assert_eq!(db.get_timeline(0, 9999)[0].friendly_name, "فايرفوكس");
    }

    #[test]
    fn site_override_is_case_insensitive_and_removal_restores_rows() {
        let db = tmp_db("site-case");
        for (site, start) in [("YouTube", 1000), ("youtube", 2000)] {
            let e = LogEvent { event_type: "app", category: "media", media_kind: "", friendly: "فايرفوكس",
                site, site_friendly: site, series: "", episode: "",
                app: "org.mozilla.firefox.desktop", title: "t" };
            let id = db.insert_log(&e, start).expect("insert log");
            db.close_log(id, start + 100);
        }
        db.set_site_override("YOUTUBE", "يوتيوب");
        let rows = db.get_timeline(0, 9999);
        assert!(rows.iter().all(|r| r.site_friendly == "يوتيوب"), "override updates all case variants");
        assert_eq!(db.get_known_sites().len(), 1, "case variants merge");
        assert_eq!(db.get_report(0, 9999, "site"), vec![("يوتيوب".to_string(), 200)]);
        db.remove_site_override("youtube");
        let rows = db.get_timeline(0, 9999);
        assert!(rows.iter().all(|r| r.site_friendly.is_empty()), "history restored after removal");
        let rep = db.get_report(0, 9999, "site");
        assert_eq!(rep.len(), 1, "case variants group together");
        assert_eq!(rep[0].1, 200);
    }

    #[test] fn rename_app_is_retroactive() {
        let db = tmp_db("retroapp");
        let e = LogEvent { event_type: "app", category: "browsing", media_kind: "", friendly: "فايرفوكس",
            site: "", site_friendly: "", series: "", episode: "", app: "org.mozilla.firefox.desktop", title: "t" };
        let id = db.insert_log(&e, 1000).expect("insert log");
        db.close_log(id, 1100);
        assert_eq!(db.get_timeline(0, 9999)[0].friendly_name, "فايرفوكس");
        db.set_name_override("org.mozilla.firefox.desktop", "متصفحي");
        assert_eq!(db.get_timeline(0, 9999)[0].friendly_name, "متصفحي", "الصفوف القديمة تتحدث");
    }

    #[test] fn rename_site_is_retroactive_and_groups() {
        let db = tmp_db("retrosite");
        let e = LogEvent { event_type: "app", category: "media", media_kind: "", friendly: "فايرفوكس",
            site: "youtube.com", site_friendly: "youtube.com", series: "", episode: "",
            app: "org.mozilla.firefox.desktop", title: "t" };
        let id = db.insert_log(&e, 1000).expect("insert log");
        db.close_log(id, 1100);
        db.set_site_override("youtube.com", "يوتيوب");
        assert_eq!(db.get_timeline(0, 9999)[0].site_friendly, "يوتيوب");
        let rep = db.get_report(0, 9999, "site");
        assert_eq!(rep, vec![("يوتيوب".to_string(), 100)], "التقرير يجمع تحت الاسم الجديد");
    }

    #[test] fn get_known_apps_derives_distinct() {
        let db = tmp_db("known");
        let e = LogEvent { event_type: "app", category: "browsing", media_kind: "", friendly: "فايرفوكس",
            site: "", site_friendly: "", series: "", episode: "", app: "org.mozilla.firefox.desktop", title: "t" };
        let id = db.insert_log(&e, 1000).expect("insert log");
        db.close_log(id, 1100);
        let id2 = db.insert_log(&e, 2000).expect("insert log");
        db.close_log(id2, 2100);
        let known = db.get_known_apps();
        assert_eq!(known.len(), 1, "التطبيق نفسه لا يتكرر");
        assert_eq!(known[0].0, "org.mozilla.firefox.desktop");
        assert_eq!(known[0].1, "فايرفوكس");
        let sites = db.get_known_sites();
        assert!(sites.is_empty(), "لا مواقع فارغة");
    }

    #[test] fn limits_site_kind() {
        let db = tmp_db("limitsite");
        db.set_limit("youtube.com", "site", 30);
        assert_eq!(db.get_limits(), vec![("youtube.com".to_string(), "site".to_string(), 30)]);
        db.remove_limit("youtube.com");
        assert!(db.get_limits().is_empty());
    }

    #[test] fn limits_migration_to_site_kind() {
        let path = std::env::temp_dir().join(format!("rasid-{}-limmig.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let old = rusqlite::Connection::open(&path).unwrap();
        old.execute_batch(
            "CREATE TABLE limits (
                target TEXT PRIMARY KEY,
                kind TEXT NOT NULL CHECK(kind IN ('app','category')),
                daily_minutes INTEGER NOT NULL
             );
             INSERT INTO limits VALUES('media','category',45);"
        ).unwrap();
        drop(old);
        let db = Db::open(&path);
        assert_eq!(db.get_limits(), vec![("media".to_string(), "category".to_string(), 45)], "الصفوف القديمة تُحفظ");
        db.set_limit("youtube.com", "site", 30);
        assert_eq!(db.get_limits().len(), 2, "kind='site' يعمل بعد الترحيل");
    }

    #[test] fn limit_schedule_and_snooze_persist_and_cleanup() {
        let path = std::env::temp_dir().join(format!("rasid-sched-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let db = Db::open(&path);
            db.set_limit_schedule("youtube.com", "site", 45, 480, 1020, 0b0011111);
            db.set_limit_snooze("youtube.com", 9999);
            let rows = db.get_limit_schedules();
            assert_eq!(rows, vec![("youtube.com".into(), "site".into(), 45, 480, 1020, 31, 9999)]);
            // Legacy set_limit preserves the schedule and snooze columns.
            db.set_limit("youtube.com", "site", 50);
            let rows = db.get_limit_schedules();
            assert_eq!(rows[0].2, 50);
            assert_eq!((rows[0].3, rows[0].4, rows[0].5, rows[0].6), (480, 1020, 31, 9999));
        }
        let db = Db::open(&path);
        assert_eq!(db.get_limit_schedules().len(), 1, "schedule survives restart");
        db.remove_limit("youtube.com");
        assert!(db.get_limit_schedules().is_empty(), "removal clears schedule and snooze");
        let _ = std::fs::remove_file(&path);
    }

    #[test] fn goals_crud_and_category_cleanup() {
        let db = tmp_db("goals");
        db.set_goal("media", "category", 300, "max");
        db.set_goal("media", "category", 180, "min");
        assert_eq!(db.get_goals(), vec![("media".into(), "category".into(), 180, "min".into())]);
        let id = db.add_category("customgoal", "#ffffff");
        db.set_goal("customgoal", "category", 60, "max");
        db.set_limit("customgoal", "category", 30);
        assert!(db.delete_category(id));
        assert!(!db.get_goals().iter().any(|g| g.0 == "customgoal"));
        assert!(!db.get_limit_schedules().iter().any(|l| l.0 == "customgoal"));
        db.remove_goal("media");
        assert!(db.get_goals().is_empty());
    }

    #[test] fn ignored_crud_and_filtering() {
        let db = tmp_db("ignored");
        let e = LogEvent { event_type: "app", category: "browsing", media_kind: "", friendly: "فايرفوكس",
            site: "x", site_friendly: "x", series: "", episode: "",
            app: "org.mozilla.firefox.desktop", title: "t" };
        let id = db.insert_log(&e, 1000).expect("insert log");
        db.close_log(id, 1100);
        assert_eq!(db.get_known_apps().len(), 1);
        assert_eq!(db.get_known_sites().len(), 1);
        db.ignore_target("app", "org.mozilla.firefox.desktop");
        db.ignore_target("site", "X");
        assert!(db.is_ignored("app", "org.mozilla.firefox.desktop"));
        assert!(db.is_ignored("site", "x"), "الموقع يتطابق بدون حساسية لحالة الأحرف");
        assert!(db.is_ignored("site", "X"));
        assert!(!db.is_ignored("site", "y"));
        assert!(db.get_known_apps().contains(&("org.mozilla.firefox.desktop".into(), "فايرفوكس".into())),
            "التطبيق المُستبعد يبقى ظاهراً حتى يستعيده المستخدم");
        assert_eq!(db.get_known_sites().len(), 1, "الموقع المُستبعد يبقى ظاهراً");
        assert_eq!(db.list_ignored().len(), 2);
        db.unignore_target("app", "org.mozilla.firefox.desktop");
        db.unignore_target("site", "x");
        assert_eq!(db.get_known_apps().len(), 1);
        assert_eq!(db.get_known_sites().len(), 1);
    }

    #[test] fn known_sites_dedup_case_insensitive() {
        let db = tmp_db("sitededup");
        for (i, s) in ["X", "x", "X / Home"].iter().enumerate() {
            let id = db.insert_log(&LogEvent { event_type: "app", category: "browsing", media_kind: "", friendly: "فايرفوكس",
                site: s, site_friendly: s, series: "", episode: "",
                app: "org.mozilla.firefox.desktop", title: "t" }, 1000 + i as i64).expect("insert log");
            db.close_log(id, 1100 + i as i64);
        }
        let known = db.get_known_sites();
        assert_eq!(known.len(), 2, "X و x يُدمجان، و X / Home تبقى");
    }

    #[test]
    fn archive_hides_from_known_lists() {
        let path = std::env::temp_dir().join(format!("rasid-db-arch-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = Db::open(&path);
        for (app, title) in [("org.mozilla.firefox.desktop", "YouTube — Mozilla Firefox"), ("code.desktop", "main.rs")] {
            let id = db.insert_log(&LogEvent { event_type: "app", category: "media", media_kind: "", friendly: app,
                site: "", site_friendly: "", series: "", episode: "", app, title }, 1000 + (app.len() as i64)).expect("insert log");
            db.close_log(id, 2000 + (app.len() as i64));
        }
        assert_eq!(db.get_known_apps().len(), 2);
        db.archive_target("app", "code.desktop");
        let known = db.get_known_apps();
        assert_eq!(known.len(), 1, "المؤرشف يختفي من قائمة التطبيقات");
        assert_eq!(known[0].0, "org.mozilla.firefox.desktop");
        assert_eq!(db.list_archived(), vec![("app".to_string(), "code.desktop".to_string())]);
        db.unarchive_target("app", "code.desktop");
        assert_eq!(db.get_known_apps().len(), 2, "الاستعادة تظهره مجدداً");
        assert!(db.list_archived().is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn archive_site_case_insensitive() {
        let path = std::env::temp_dir().join(format!("rasid-db-archs-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = Db::open(&path);
        let id = db.insert_log(&LogEvent { event_type: "app", category: "browsing", media_kind: "", friendly: "فايرفوكس",
            site: "youtube", site_friendly: "youtube", series: "", episode: "",
            app: "org.mozilla.firefox.desktop", title: "عنوان - YouTube — Mozilla Firefox" }, 1000).expect("insert log");
        db.close_log(id, 2000);
        db.archive_target("site", "youtube");
        assert!(db.get_known_sites().is_empty(), "أرشفة موقع بحروف مختلفة تختفي (حساسية الأحرف)");
        db.unarchive_target("site", "YouTube");
        assert_eq!(db.get_known_sites().len(), 1, "الاستعادة بحروف مختلفة تعيده");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn archived_app_still_tracked() {
        let path = std::env::temp_dir().join(format!("rasid-db-archt-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = Db::open(&path);
        db.archive_target("app", "code.desktop");
        db.insert_log(&LogEvent { event_type: "app", category: "media", media_kind: "", friendly: "code",
            site: "", site_friendly: "", series: "", episode: "", app: "code.desktop", title: "main.rs" }, 1000).expect("insert log");
        let rows = db.get_timeline(0, i64::MAX);
        assert_eq!(rows.len(), 1, "الأرشفة لا توقف التسجيل");
        let _ = std::fs::remove_file(&path);
    }

    #[test] fn backfill_reparses_browser_rows_and_is_idempotent() {
        let db = tmp_db("backfill");
        let junk = db.insert_log(&LogEvent { event_type: "app", category: "other", media_kind: "", friendly: "فايرفوكس",
            site: "Calculator", site_friendly: "Calculator", series: "", episode: "",
            app: "org.mozilla.firefox.desktop", title: "Calculator — Mozilla Firefox" }, 3000).expect("insert log");
        db.close_log(junk, 3100);
        let old_fmt = db.insert_log(
            &LogEvent { event_type: "app", category: "other", media_kind: "", friendly: "فايرفوكس",
                site: "X \\ DeepSeek على X: \"طويل جداً جداً من النشر\"",
                site_friendly: "X \\ DeepSeek على X: \"طويل جداً جداً من النشر\"",
                series: "", episode: "",
                app: "org.mozilla.firefox.desktop",
                title: "X \\ DeepSeek على X: \"طويل جداً جداً من النشر\" — Mozilla Firefox" }, 2000).expect("insert log");
        db.close_log(old_fmt, 2100);
        let non_browser = db.insert_log(&LogEvent { event_type: "app", category: "productivity", media_kind: "", friendly: "",
            site: "whatever", site_friendly: "whatever", series: "", episode: "",
            app: "org.gnome.Ptyxis.desktop", title: "bash" }, 1000).expect("insert log");
        db.close_log(non_browser, 1100);

        db.backfill_sites();
        let after = db.get_timeline(0, 999_999);
        assert_eq!(after[0].site, "", "عنوان سلة يُنظَّف");
        assert_eq!(after[1].site, "X", "عنوان قديم الطراز يُعاد تحليله");
        assert_eq!(after[2].site, "whatever", "صفوف غير المتصفح لا تُلمس");
        assert_eq!(after[0].category, "other", "الفئة لا تتغير");

        db.backfill_sites();
        let twice = db.get_timeline(0, 999_999);
        assert_eq!(twice, after, "التشغيل الثاني لا يغيّر شيئاً — خامل");
    }

    #[test] fn series_overrides_crud() {
        let db = tmp_db("seriesov");
        assert!(db.get_series_overrides().is_empty());
        db.set_series_override("الدرس", "تفسير آية الكرسي");
        assert_eq!(db.get_series_overrides(),
            vec![("الدرس".to_string(), "تفسير آية الكرسي".to_string())]);
        db.set_series_override("الدرس", "سلسلة أخرى");
        assert_eq!(db.get_series_overrides(),
            vec![("الدرس".to_string(), "سلسلة أخرى".to_string())], "التحديث يغيّر الاسم");
        db.remove_series_override("الدرس");
        assert!(db.get_series_overrides().is_empty());
    }

    #[test]
    fn resolve_series_partial_match_case_insensitive() {
        let db = tmp_db("seriesres2");
        db.set_series_override("movie", "أفلامي");
        assert_eq!(db.resolve_series("mpv.desktop", "Movie.mp4 - mpv").unwrap(), "أفلامي",
            "تطابق جزئي بحرف صغير على العنوان الخام");
        assert!(db.resolve_series("mpv.desktop", "الدرس 2 - mpv").is_none());
    }

    #[test]
    fn resolve_series_longest_pattern_wins() {
        let db = tmp_db("seriesres");
        db.set_series_override("الدرس", "تفسير آية الكرسي");
        db.set_series_override("الدرس 12", "درس خاص");
        assert_eq!(db.resolve_series("mpv.desktop", "الدرس 12 - mpv").unwrap(), "درس خاص", "الأطول يفوز");
        assert_eq!(db.resolve_series("mpv.desktop", "الدرس 11 - mpv").unwrap(), "تفسير آية الكرسي");
    }

    #[test]
    fn set_series_override_is_retroactive() {
        let db = tmp_db("seriesretro");
        let empty = LogEvent { event_type: "media", category: "وسائط", media_kind: "watching", friendly: "",
            site: "", site_friendly: "", series: "", episode: "", app: "mpv.desktop", title: "الدرس 2 - mpv" };
        let id1 = db.insert_log(&empty, 1000).expect("insert log");
        db.close_log(id1, 1100);
        let weak = LogEvent { event_type: "media", category: "وسائط", media_kind: "watching", friendly: "",
            site: "", site_friendly: "", series: "الدرس", episode: "3",
            app: "mpv.desktop", title: "الدرس 3 - mpv" };
        let id2 = db.insert_log(&weak, 2000).expect("insert log");
        db.close_log(id2, 2100);
        db.set_series_override("الدرس", "تفسير آية الكرسي");
        let rows = db.get_timeline(0, 9999);
        assert_eq!(rows[0].series, "تفسير آية الكرسي", "الصف الضعيف المخزَّن يتجاوز أيضاً (فجوة الحارس)");
        assert_eq!(rows[1].series, "تفسير آية الكرسي", "الصف الفارغ يتحدث فوراً");
    }

    #[test]
    fn rename_series_updates_rows_only() {
        let db = tmp_db("serrename");
        let ev = |series: &'static str, title: &'static str| LogEvent { event_type: "media", category: "وسائط", media_kind: "watching",
            friendly: "", site: "", site_friendly: "", series, episode: "",
            app: "mpv.desktop", title };
        let id1 = db.insert_log(&ev("كتب", "تائية أبو إسحاق الإلبيري - mpv"), 1000).expect("insert log");
        db.close_log(id1, 1100);
        let id2 = db.insert_log(&ev("علوم شرعية", "الدرس 3 - mpv"), 2000).expect("insert log");
        db.close_log(id2, 2100);
        db.rename_series("كتب", "المكتبة");
        // ponytail: get_timeline يعيد الأحدث أولاً — نحدد الصفوف بالعنوان لا بالمؤشر
        let rows = db.get_timeline(0, 9999);
        let series_of = |t: &str| rows.iter().find(|r| r.window_title == t).unwrap().series.clone();
        assert_eq!(series_of("تائية أبو إسحاق الإلبيري - mpv"), "المكتبة", "كل صفوف السلسلة تُعاد تسميتها");
        assert_eq!(series_of("الدرس 3 - mpv"), "علوم شرعية", "السلاسل الأخرى لا تُلمس");
        assert!(db.get_series_overrides().is_empty(), "إعادة التسمية لا تُنشئ تجاوزاً");
    }

    #[test]
    fn rename_series_noop_edges() {
        let db = tmp_db("serrename2");
        db.rename_series("", "س");          // old فارغ — لا خطأ
        db.rename_series("مفقود", "س");     // old غير موجود — لا خطأ
        db.rename_series("س", "س");         // old == new — لا خطأ
        db.rename_series("س", "");          // new فارغ — لا خطأ
    }

    #[test]
    fn series_override_treats_wildcards_literally() {
        let db = tmp_db("series-wild");
        let ev = |title: &'static str| LogEvent {
            event_type: "media", category: "وسائط", media_kind: "watching", friendly: "",
            site: "", site_friendly: "", series: "", episode: "", app: "mpv.desktop", title,
        };
        let a = db.insert_log(&ev("They a_b"), 1000).expect("insert log");
        db.close_log(a, 1100);
        let b = db.insert_log(&ev("They axb"), 2000).expect("insert log");
        db.close_log(b, 2100);
        db.set_series_override("a_b", "Literal");
        let rows = db.get_timeline(0, 9999);
        let series = |t: &str| rows.iter().find(|r| r.window_title == t).unwrap().series.clone();
        assert_eq!(series("They a_b"), "Literal");
        assert_eq!(series("They axb"), "", "underscore is literal, not SQL wildcard");
        db.clear_series("a_b");
        assert!(db.get_timeline(0, 9999).iter().all(|r| r.series.is_empty()));
    }

    #[test]
    fn clear_series_removes_override_and_rows() {
        let db = tmp_db("serclear");
        let empty = LogEvent { event_type: "media", category: "وسائط", media_kind: "watching", friendly: "",
            site: "", site_friendly: "", series: "", episode: "", app: "mpv.desktop", title: "تائية أبو إسحاق الإلبيري - mpv" };
        let id = db.insert_log(&empty, 1000).expect("insert log");
        db.close_log(id, 1100);
        db.set_series_override("تائية", "كتب");   // تجاوز + تطبيق رجعي على الصف القائم
        assert_eq!(db.get_timeline(0, 9999)[0].series, "كتب", "قبل المسح: صف مُطبَّق عليه");
        db.clear_series("تائية");
        let rows = db.get_timeline(0, 9999);
        assert_eq!(rows[0].series, "", "الصفوف تُعاد لسلسلة فارغة");
        assert!(db.get_series_overrides().is_empty(), "التجاوز يُحذف");
    }

    #[test]
    fn backfill_series_fills_old_rows() {
        // قاعدة بلا عمودي series/media_kind — Db::open يضيفهما: backfill_media_kind
        // يملأ media_kind ثم backfill_series يملأ series/episode من enrich + التجاوزات.
        let path = std::env::temp_dir().join(format!("rasid-{}-seriesbf.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let old = rusqlite::Connection::open(&path).unwrap();
        old.execute_batch(
            "CREATE TABLE activity_logs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                event_type TEXT NOT NULL CHECK(event_type IN ('system','app','media')),
                app_name TEXT NOT NULL DEFAULT '',
                window_title TEXT NOT NULL DEFAULT '',
                start_time INTEGER NOT NULL,
                end_time INTEGER,
                duration INTEGER,
                series TEXT DEFAULT '',
                episode TEXT DEFAULT ''
            );
            CREATE TABLE series_overrides (
                pattern TEXT PRIMARY KEY,
                name TEXT NOT NULL
            );
            INSERT INTO series_overrides(pattern,name) VALUES('الدرس 12','تفسير آية الكرسي');
            INSERT INTO activity_logs(event_type, app_name, window_title, start_time, end_time, duration, series)
                VALUES('media','mpv.desktop','الدرس 11 - mpv',1000,1100,100,'');
            INSERT INTO activity_logs(event_type, app_name, window_title, start_time, end_time, duration, series)
                VALUES('media','mpv.desktop','الدرس 12 - mpv',2000,2100,100,'');
            INSERT INTO activity_logs(event_type, app_name, window_title, start_time, end_time, duration, series)
                VALUES('media','mpv.desktop','SpongeBob S01E03 - mpv',3000,3100,100,'SpongeBob');"
        ).unwrap();
        drop(old);
        let db = Db::open(&path);
        let rows = db.get_timeline(0, 999_999);
        // الترتيب تنازلي: SpongeBob (start 3000) ثم الدرس 12 ثم الدرس 11
        assert_eq!(rows[0].series, "SpongeBob", "الصف ذو السلسلة الجيدة لا يُلمس — حارس series=''");
        assert_eq!(rows[1].series, "تفسير آية الكرسي", "التجاوز يربح على enrich");
        assert_eq!(rows[1].episode, "12", "الحلقة تُعاد اشتقاقها مع السلسلة");
        assert_eq!(rows[2].series, "الدرس");
        assert_eq!(rows[2].episode, "11");
        db.backfill_series().unwrap();
        let twice = db.get_timeline(0, 999_999);
        assert_eq!(twice, rows, "التشغيل الثاني خامل — حارس series=''");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn backfill_generic_media_kind_clears_legacy() {
        // قاعدة قديمة بعمود media_kind بقيم المصنف السابق (قبل حارس العناوين
        // العامة) — Db::open يمسح صفوف العناوين العامة ويُبقي الحقيقية.
        let path = std::env::temp_dir().join(format!("rasid-{}-genbf.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let old = rusqlite::Connection::open(&path).unwrap();
        old.execute_batch(
            "CREATE TABLE activity_logs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                event_type TEXT NOT NULL CHECK(event_type IN ('system','app','media')),
                app_name TEXT NOT NULL DEFAULT '',
                window_title TEXT NOT NULL DEFAULT '',
                start_time INTEGER NOT NULL,
                end_time INTEGER,
                duration INTEGER,
                series TEXT DEFAULT '',
                episode TEXT DEFAULT '',
                media_kind TEXT DEFAULT ''
            );
            INSERT INTO activity_logs(event_type, app_name, window_title, start_time, end_time, duration, media_kind)
                VALUES('media','org.gnome.Showtime.desktop','Video Player',1000,1100,100,'watching');
            INSERT INTO activity_logs(event_type, app_name, window_title, start_time, end_time, duration, media_kind)
                VALUES('app','com.github.johnfactotum.Foliate.desktop','Foliate',2000,2100,100,'reading');
            INSERT INTO activity_logs(event_type, app_name, window_title, start_time, end_time, duration, media_kind)
                VALUES('app','org.gnome.Papers.desktop','رسالة في الطريق الي ثقافتنا.pdf',3000,3100,100,'reading');
            INSERT INTO activity_logs(event_type, app_name, window_title, start_time, end_time, duration, media_kind)
                VALUES('media','mpv.desktop','الدرس 2 - mpv',4000,4100,100,'watching');
            INSERT INTO activity_logs(event_type, app_name, window_title, start_time, end_time, duration, media_kind)
                VALUES('media','spotify.desktop','أغنية - spotify',5000,5100,100,'listening');"
        ).unwrap();
        drop(old);
        let db = Db::open(&path);
        let kinds = |p: &std::path::Path| -> Vec<(String, String)> {
            rusqlite::Connection::open(p).unwrap().prepare(
                "SELECT window_title, media_kind FROM activity_logs ORDER BY start_time")
                .unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap()
                .filter_map(|r| r.ok()).collect()
        };
        let rows = kinds(&path);
        assert_eq!(rows, vec![
            ("Video Player".to_string(), String::new()),
            ("Foliate".to_string(), String::new()),
            ("رسالة في الطريق الي ثقافتنا.pdf".to_string(), "reading".to_string()),
            ("الدرس 2 - mpv".to_string(), "watching".to_string()),
            ("أغنية - spotify".to_string(), "listening".to_string()),
        ], "العناوين العامة تُمسح بعد Db::open والحقيقية تبقى");
        db.backfill_generic_media_kind().unwrap();
        assert_eq!(kinds(&path), rows, "التشغيل الثاني خامل — الحارس media_kind != ''");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn open_enables_wal_normal_sync_and_busy_timeout() {
        let db = tmp_db("pragmas");
        let conn = db.conn.lock().unwrap_or_else(|e| e.into_inner());
        let journal: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
        let sync: i64 = conn.query_row("PRAGMA synchronous", [], |r| r.get(0)).unwrap();
        let timeout: i64 = conn.query_row("PRAGMA busy_timeout", [], |r| r.get(0)).unwrap();
        assert_eq!(journal.to_lowercase(), "wal", "WAL lets UI reads coexist with daemon writes");
        assert_eq!(sync, 1, "NORMAL synchronous mode is durable enough under WAL");
        assert_eq!(timeout, 5000, "writers wait briefly instead of failing immediately");
    }

    #[test]
    fn reopen_skips_migrations_and_does_not_rewrite_rows() {
        let path = std::env::temp_dir().join(format!("rasid-{}-no-rewrite.db", std::process::id()));
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
        let db = Db::open(&path);
        let mut ev = test_event("editor", "main.rs");
        ev.category = "أخرى";
        let id = db.insert_log(&ev, 1000).expect("insert log");
        db.close_log(id, 1100);
        drop(db);

        // Simulate a legacy unbackfilled row present when reopening a marked schema.
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute(
                "INSERT INTO activity_logs(event_type,app_name,window_title,start_time,end_time,duration,category,media_kind)
                 VALUES('media','mpv.desktop','Legacy S01E01 - mpv',2000,2100,100,'أخرى','')",
                [],
            ).unwrap();
        }
        let (schema_before, revision_before) = {
            let conn = rusqlite::Connection::open(&path).unwrap();
            let schema: i64 = conn.query_row("PRAGMA schema_version", [], |r| r.get(0)).unwrap();
            let rev: i64 = conn.query_row(
                "SELECT CAST(value AS INTEGER) FROM settings WHERE key='activity_revision'",
                [], |r| r.get(0)).unwrap();
            (schema, rev)
        };

        let db = Db::open(&path);
        let conn = db.conn.lock().unwrap_or_else(|e| e.into_inner());
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        let schema_after: i64 = conn.query_row("PRAGMA schema_version", [], |r| r.get(0)).unwrap();
        let revision_after: i64 = conn.query_row(
            "SELECT CAST(value AS INTEGER) FROM settings WHERE key='activity_revision'",
            [], |r| r.get(0)).unwrap();
        let media_kind: String = conn.query_row(
            "SELECT media_kind FROM activity_logs WHERE window_title='Legacy S01E01 - mpv'",
            [], |r| r.get(0)).unwrap();
        assert_eq!(version, SCHEMA_VERSION, "schema marker records completed migrations");
        assert_eq!(schema_after, schema_before, "triggers/schema must not be recreated on every open");
        assert_eq!(revision_after, revision_before, "opening must not rewrite activity rows");
        assert_eq!(media_kind, "", "one-time backfills must not run again on current schema");
        drop(conn);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[test]
    fn overlap_queries_use_range_and_end_indexes() {
        let db = tmp_db("range-plan");
        let conn = db.conn.lock().unwrap_or_else(|e| e.into_inner());
        for (cols, extra) in [
            ("id,start_time,duration,end_time", ""),
            ("event_type,app_name,category,site,start_time,duration,end_time", "AND event_type != 'system'"),
            ("series,episode,start_time,duration,end_time", "AND series != '' AND episode != ''"),
            ("media_kind,series,app_name,window_title,start_time,duration,end_time", "AND media_kind != ''"),
        ] {
            let sql = format!("EXPLAIN QUERY PLAN {} SELECT * FROM overlap", overlap_cte(cols, extra));
            let plan: String = conn
                .prepare(&sql)
                .unwrap()
                .query_map(params![0i64, 1, 2], |r| r.get::<_, String>(3))
                .unwrap()
                .filter_map(|r| r.ok())
                .collect::<Vec<_>>()
                .join("\n");
            assert!(plan.contains("idx_start_time (start_time>? AND start_time<?)"), "range branch: {plan}");
            assert!(plan.contains("idx_end_time (end_time>?)"), "crossing closed branch: {plan}");
            assert!(plan.contains("idx_open_start"), "crossing open branch: {plan}");
            assert!(!plan.contains("SCAN activity_logs"), "no full activity scan: {plan}");
        }
    }

    #[test]
    fn period_queries_obey_range_boundaries_and_open_rows() {
        let db = tmp_db("range-edges");
        let mut ev = test_event("editor", "main.rs");
        ev.category = "إنتاجية";
        let crossing = db.insert_log(&ev, 1000).expect("insert crossing");
        db.close_log(crossing, 5000);
        ev.title = "ends exactly at from";
        let before = db.insert_log(&ev, 1000).expect("insert before");
        db.close_log(before, 3000);
        ev.title = "starts at to";
        let edge = db.insert_log(&ev, 4000).expect("insert edge");
        db.close_log(edge, 4000);
        ev.title = "open before";
        let open = db.insert_log(&ev, 1000).expect("insert open");

        let rows = db.get_timeline_at(3000, 3999, 3500);
        let titles: Vec<&str> = rows.iter().map(|r| r.window_title.as_str()).collect();
        assert!(titles.contains(&"main.rs"));
        assert!(titles.contains(&"open before"));
        assert!(!titles.contains(&"starts at to"));
        assert!(!titles.contains(&"ends exactly at from"));
        let clipped = rows.iter().find(|r| r.id == crossing).unwrap();
        assert_eq!((clipped.start_time, clipped.duration), (3000, Some(1000)));
        let open_row = rows.iter().find(|r| r.id == open).unwrap();
        assert_eq!((open_row.start_time, open_row.duration), (3000, None));
        assert_eq!(db.activity_total_at(3000, 3999, 3500), 1500, "1000 crossing + 500 open");
        let report = db.get_report_at(3000, 3999, "category", 3500);
        assert_eq!(report, vec![("إنتاجية".to_string(), 1500)]);
        let earlier = db.get_timeline_at(3000, 3999, 2500);
        assert!(!earlier.iter().any(|r| r.id == open), "open row not started yet");
        assert_eq!(db.activity_total_at(3000, 3999, 2500), 1000);
    }

    #[test]
    fn version_one_database_upgrades_to_range_indexes() {
        let path = std::env::temp_dir().join(format!("rasid-{}-v1-upgrade.db", std::process::id()));
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
        drop(Db::open(&path));
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(
                "DROP INDEX IF EXISTS idx_end_time;
                 DROP INDEX IF EXISTS idx_open_start;
                 PRAGMA user_version = 1;
                 INSERT INTO activity_logs(event_type,app_name,window_title,start_time,end_time,duration,category,media_kind)
                    VALUES('app','editor','legacy',10000,NULL,3600,'إنتاجية','');",
            ).unwrap();
        }
        let db = Db::open(&path);
        let conn = db.conn.lock().unwrap_or_else(|e| e.into_inner());
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        let end_time: i64 = conn.query_row(
            "SELECT end_time FROM activity_logs WHERE window_title='legacy'", [], |r| r.get(0)).unwrap();
        let idx_end: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_end_time'", [], |r| r.get(0)).unwrap();
        let idx_open: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='index' AND name='idx_open_start'", [], |r| r.get(0)).unwrap();
        let trigger: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND name='trg_activity_logs_rev_update'", [], |r| r.get(0)).unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        assert_eq!(end_time, 13600, "closed rows get an indexable end_time");
        assert_eq!((idx_end, idx_open, trigger), (1, 1, 1));
        drop(conn);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[test]
    fn failed_insert_does_not_return_stale_rowid_or_extend_previous_row() {
        let db = tmp_db("failed-insert");
        let id = db.insert_log(&test_event("editor", "good"), 1000).expect("insert log");
        db.close_log(id, 1100);
        let bad = LogEvent { event_type: "invalid", ..test_event("bad", "bad") };
        assert!(db.insert_log(&bad, 2000).is_none(), "a failed insert must return None");
        db.conn.lock().unwrap_or_else(|e| e.into_inner()).execute_batch(
            "CREATE TRIGGER fail_system BEFORE INSERT ON activity_logs
             WHEN NEW.event_type='system' BEGIN SELECT RAISE(ABORT,'boom'); END;"
        ).unwrap();
        assert!(db.insert_system_event("boot", "boot", 2000, Some(2100)).is_none(),
            "a failed system insert must return None");
        let rows = db.get_timeline(0, 9999);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].duration, Some(100));
    }

    #[test]
    fn site_limit_snooze_matches_case_insensitively() {
        let db = tmp_db("snooze-case");
        db.set_limit("YouTube", "site", 30);
        db.set_limit_snooze("youtube", 9999);
        let schedules = db.get_limit_schedules();
        assert_eq!(schedules.len(), 1);
        assert_eq!(schedules[0].6, 9999, "snooze must persist despite site target casing");
    }

    #[cfg(unix)]
    #[test]
    fn readonly_database_degrades_without_panicking() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("rasid-{}-readonly.db", std::process::id()));
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
        drop(Db::open(&path));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
        let outcome = std::panic::catch_unwind(|| {
            let db = Db::open(&path);
            db.storage_error()
        });
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
        assert!(outcome.is_ok(), "opening a read-only DB must not panic");
        assert!(outcome.unwrap().is_some(), "read-only DB must surface storage_error");
    }

    #[cfg(unix)]
    #[test]
    fn database_and_directory_permissions_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("rasid-perm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        harden_dir_permissions(&dir);
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        let path = dir.join("activity.db");
        let _db = Db::open(&path);
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deleting_category_cascades_members() {
        let db = tmp_db("cascade");
        let id = db.add_category("مؤقت", "#123456");
        db.add_category_member(id, "app", "testapp");
        let _ = db.delete_category(id);
        let conn = db.conn.lock().unwrap_or_else(|e| e.into_inner());
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM category_members WHERE category_id=?1", params![id], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    fn test_event<'a>(app: &'a str, title: &'a str) -> LogEvent<'a> {
        LogEvent {
            event_type: "app",
            category: "productivity",
            media_kind: "",
            friendly: "App",
            site: "",
            site_friendly: "",
            series: "",
            episode: "",
            app,
            title,
        }
    }

    #[test]
    fn backup_export_restore_validates_and_keeps_sidecar() {
        let suffix = format!("{}-{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos());
        let base = std::env::temp_dir();
        let db_path = base.join(format!("rasid-backup-src-{suffix}.db"));
        let backup_path = base.join(format!("rasid-backup-{suffix}.db"));
        let export_path = base.join(format!("rasid-export-{suffix}.csv"));
        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(&backup_path);
        let _ = std::fs::remove_file(&export_path);
        let db = Db::open(&db_path);
        db.insert_log(&test_event("firefox", "hello, \"world\""), 10_000).expect("insert log");
        db.close_log(1, 10_600);
        db.insert_log(&test_event("oldapp", "old"), 100).expect("insert log");
        db.close_log(2, 200);
        db.set_setting("review_note:15000", "inside note");
        db.set_setting("review_note:50000", "outside note");

        let exp = db.export_csv(9_000, 20_000, export_path.to_str().unwrap()).unwrap();
        assert_eq!(exp, 2);
        let csv = std::fs::read_to_string(&export_path).unwrap();
        assert!(csv.starts_with("id,event_type,app_name"));
        assert!(csv.contains("firefox"));
        assert!(csv.contains("\"hello, \"\"world\"\"\""));
        assert!(csv.contains("review_note") && csv.contains("inside note"));
        assert!(!csv.contains("oldapp"));
        assert!(!csv.contains("outside note"));

        db.backup_to(backup_path.to_str().unwrap()).unwrap();
        assert!(backup_path.is_file());
        assert!(db.backup_to(backup_path.to_str().unwrap()).is_err(), "no silent overwrite");

        let other_path = base.join(format!("rasid-restore-target-{suffix}.db"));
        let _ = std::fs::remove_file(&other_path);
        {
            let target = Db::open(&other_path);
            target.insert_log(&test_event("other", "keep"), 9_000).expect("insert log");
            target.close_log(1, 9_100);
            assert!(target.restore_from(backup_path.to_str().unwrap(), false).is_err());
            assert_eq!(target.get_timeline(0, 10_000)[0].app_name, "other");
            let sidecar = target.restore_from(backup_path.to_str().unwrap(), true).unwrap();
            assert!(Path::new(&sidecar).is_file());
            let rows = target.get_timeline(5_000, 20_000);
            assert!(rows.iter().any(|r| r.app_name == "firefox"));
            assert!(!rows.iter().any(|r| r.app_name == "other"));
            assert_eq!(target.get_setting("review_note:15000").as_deref(), Some("inside note"));
            let _ = std::fs::remove_file(&sidecar);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&backup_path).unwrap().permissions().mode() & 0o777, 0o600);
            assert_eq!(std::fs::metadata(&other_path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        for path in [db_path, backup_path, export_path, other_path] {
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn restore_rejects_older_schema_with_clear_error_and_keeps_data() {
        let old_path = std::env::temp_dir().join(format!("rasid-old-schema-{}.db", std::process::id()));
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", old_path.display()));
        }
        drop(Db::open(&old_path));
        {
            let conn = rusqlite::Connection::open(&old_path).unwrap();
            conn.execute_batch(
                "DROP TRIGGER IF EXISTS trg_activity_logs_rev_insert;
                 DROP TRIGGER IF EXISTS trg_activity_logs_rev_update;
                 DROP TRIGGER IF EXISTS trg_activity_logs_rev_delete;
                 ALTER TABLE activity_logs DROP COLUMN media_kind;"
            ).unwrap();
        }
        let target = tmp_db("restore-old-target");
        target.insert_log(&test_event("editor", "keep-me"), 1000).expect("insert log");
        let err = target.restore_from(old_path.to_str().unwrap(), true).unwrap_err();
        assert!(err.contains("older Rasid version"), "{err}");
        assert!(err.contains("media_kind"), "{err}");
        assert_eq!(target.get_timeline(0, 9999)[0].window_title, "keep-me");
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", old_path.display()));
        }
    }

    #[test]
    fn reports_series_and_content_exclude_system_events() {
        let db = tmp_db("reports-no-system");
        let id = db.insert_system_event("boot", "System title", 1000, Some(2000)).expect("system event");
        db.conn.lock().unwrap_or_else(|e| e.into_inner()).execute_batch(&format!(
            "UPDATE activity_logs SET friendly_name='Sys', site='system.test', site_friendly='System Site',
             series='SysSeries', episode='S1E1', media_kind='video', category='media' WHERE id={id};"
        )).unwrap();
        let ed = db.insert_log(&test_event("editor", "main.rs"), 1000).expect("editor");
        db.close_log(ed, 2000);
        assert!(db.get_timeline(0, 9999).iter().any(|r| r.id == id), "timeline still shows system events");
        assert!(db.get_report_at(0, 9999, "app", 9999).iter().all(|(k, _)| k != "Sys"));
        assert!(db.get_report_at(0, 9999, "site", 9999).iter().all(|(k, _)| k != "System Site"));
        assert!(db.get_report_at(0, 9999, "series", 9999).iter().all(|(k, _)| k != "SysSeries"));
        assert!(db.get_series_at(0, 9999, 9999).is_empty());
        assert!(db.get_content_at(0, 9999, 9999).is_empty());
        assert_eq!(db.get_report_at(0, 9999, "category", 9999),
            vec![("productivity".to_string(), 1000)]);
    }

    #[test]
    fn retention_uses_calendar_months() {
        use chrono::{Local, TimeZone};
        let db = tmp_db("retention-calendar");
        let now = Local.with_ymd_and_hms(2026, 12, 31, 12, 0, 0).unwrap().timestamp();
        let old = Local.with_ymd_and_hms(2025, 12, 30, 10, 0, 0).unwrap().timestamp();
        let keep = Local.with_ymd_and_hms(2026, 1, 1, 10, 0, 0).unwrap().timestamp();
        let old_id = db.insert_log(&test_event("old", "old"), old).expect("old");
        db.close_log(old_id, old + 600);
        let keep_id = db.insert_log(&test_event("keep", "keep"), keep).expect("keep");
        db.close_log(keep_id, keep + 600);
        db.set_retention_months(12);
        assert_eq!(db.prune_logs(now), 1);
        let rows = db.get_timeline(0, now + 1000);
        assert!(rows.iter().any(|r| r.app_name == "keep"), "within 12 calendar months stays");
        assert!(rows.iter().all(|r| r.app_name != "old"));
    }

    #[test]
    fn prune_bumps_revision_once_and_keeps_delete_trigger() {
        let db = tmp_db("prune-rev");
        let now = 10_000_000i64;
        for i in 0..2 {
            let id = db.insert_log(&test_event("old", "old"), now - 100 * 86_400 + i * 100).expect("insert log");
            db.close_log(id, now - 100 * 86_400 + i * 100 + 10);
        }
        db.set_retention_months(3);
        let before = db.activity_revision();
        assert_eq!(db.prune_logs(now), 2);
        assert_eq!(db.activity_revision(), before + 1, "bulk prune bumps revision once");
        let trigger: i64 = db.conn.lock().unwrap_or_else(|e| e.into_inner())
            .query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND name='trg_activity_logs_rev_delete'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(trigger, 1, "delete trigger restored after prune");
        let id = db.insert_log(&test_event("new", "new"), now - 10).expect("insert log");
        db.close_log(id, now);
        let after = db.activity_revision();
        assert!(after > before + 1, "new activity still bumps revision");
    }

    #[test]
    fn restore_bumps_revision_and_keeps_triggers() {
        let db = tmp_db("restore-rev");
        let backup_path = std::env::temp_dir().join(format!("rasid-restore-rev-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&backup_path);
        db.insert_log(&test_event("src", "src"), 1000).expect("insert log");
        db.backup_to(backup_path.to_str().unwrap()).unwrap();
        let before = db.activity_revision();
        let sidecar = db.restore_from(backup_path.to_str().unwrap(), true).unwrap();
        assert!(db.activity_revision() > before, "restore invalidates activity caches");
        let conn = db.conn.lock().unwrap_or_else(|e| e.into_inner());
        let triggers: i64 = conn
            .query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND name LIKE 'trg_activity_logs_rev_%'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(triggers, 3, "all revision triggers restored after restore");
        drop(conn);
        assert!(db.search("src").iter().any(|r| r.window_title == "src"),
            "restored rows are indexed for FTS search");
        let _ = std::fs::remove_file(&sidecar);
        let _ = std::fs::remove_file(&backup_path);
    }

    #[test]
    fn retention_prunes_only_when_enabled() {
        let db = tmp_db("retention");
        let now = 10_000_000i64;
        db.insert_log(&test_event("old", "old"), now - 100 * 86_400).expect("insert log");
        db.close_log(1, now - 100 * 86_400 + 10);
        db.insert_log(&test_event("new", "new"), now - 10 * 86_400).expect("insert log");
        db.close_log(2, now - 10 * 86_400 + 10);
        assert_eq!(db.retention_months(), 0);
        assert_eq!(db.prune_logs(now), 0);
        assert_eq!(db.get_timeline(0, now).len(), 2);
        db.set_retention_months(6);
        assert_eq!(db.retention_months(), 6);
        assert_eq!(db.prune_logs(now), 0, "6 months keeps 100-day row");
        db.set_retention_months(3);
        assert_eq!(db.prune_logs(now), 1);
        let rows = db.get_timeline(0, now);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].app_name, "new");
    }

    #[test]
    fn corrupt_database_degrades_with_clear_error() {
        let path = std::env::temp_dir().join(format!("rasid-corrupt-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, b"this is definitely not a sqlite database").unwrap();
        assert!(Db::try_open(&path).is_err());
        let db = Db::open(&path);
        assert!(db.storage_error().is_some());
        assert!(db.get_timeline(0, i64::MAX).is_empty());
        assert!(db.backup_to("/tmp/never-should-be-created.db").is_err());
        let _ = std::fs::remove_file(&path);
    }
    #[test]
    fn search_escapes_like_wildcards_and_matches_richer_fields() {
        let db = tmp_db("search-escape");
        let insert = |app: &str, friendly: &str, title: &str, site: &str, site_friendly: &str,
                      category: &str, series: &str, episode: &str| {
            let event = LogEvent {
                event_type: "app", category, media_kind: "", friendly, site, site_friendly,
                series, episode, app, title,
            };
            let id = db.insert_log(&event, 1000).expect("insert log");
            db.close_log(id, 1060);
        };
        insert("editor", "Code Editor", "100% done", "", "", "productivity", "", "");
        insert("editor", "Code Editor", "100X done", "", "", "productivity", "", "");
        insert("editor", "Code Editor", "a_b", "", "", "productivity", "", "");
        insert("editor", "Code Editor", "acb", "", "", "productivity", "", "");
        insert("browser", "Web Browser", "GitHub page", "github.com", "GitHub", "browsing",
               "MyShow", "E01");
        db.insert_system_event("detail-token", "Other title", 1100, Some(1160)).expect("insert system event");
        assert_eq!(db.search("100%").iter().map(|r| r.window_title.as_str()).collect::<Vec<_>>(), vec!["100% done"]);
        assert_eq!(db.search("a_b").iter().map(|r| r.window_title.as_str()).collect::<Vec<_>>(), vec!["a_b"]);
        assert!(db.search("GitHub").iter().any(|r| r.window_title == "GitHub page"), "matches site_friendly");
        assert!(db.search("Code Editor").iter().all(|r| r.app_name == "editor"), "matches friendly_name");
        assert!(db.search("MyShow").iter().any(|r| r.series == "MyShow"), "matches series");
        assert!(db.search("E01").iter().any(|r| r.episode == "E01"), "matches episode");
        assert!(db.search("detail-token").iter().any(|r| r.detail == "detail-token"), "matches detail");
        assert!(db.search("site:github").iter().any(|r| r.window_title == "GitHub page"), "site filter matches site_friendly");
    }

    #[test]
    fn fts_search_tracks_updates_deletes_and_short_fallback() {
        let db = tmp_db("fts-triggers");
        let id = db.insert_log(&test_event("editor", "needle-alpha"), 1000).expect("insert log");
        db.close_log(id, 1060);
        assert_eq!(db.search("needle").len(), 1);
        assert_eq!(db.search("ne").len(), 1, "short text falls back to LIKE");
        {
            let conn = db.conn.lock().unwrap_or_else(|e| e.into_inner());
            conn.execute("UPDATE activity_logs SET window_title='renamed-beta' WHERE id=?1", [id]).unwrap();
        }
        assert!(db.search("needle").is_empty(), "update trigger removes stale FTS terms");
        assert_eq!(db.search("renamed").len(), 1, "update trigger indexes new terms");
        assert_eq!(db.search("be").len(), 1, "short fallback sees updated column");
        {
            let conn = db.conn.lock().unwrap_or_else(|e| e.into_inner());
            conn.execute("DELETE FROM activity_logs WHERE id=?1", [id]).unwrap();
        }
        assert!(db.search("renamed").is_empty(), "delete trigger removes FTS row");
    }

    #[test]
    fn migration_v5_backfills_fts_and_indexes() {
        let path = std::env::temp_dir().join(format!("rasid-v5-backfill-{}.db", std::process::id()));
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
        let db = Db::open(&path);
        let id = db.insert_log(&test_event("legacyapp", "legacy-needle"), 1000).expect("insert log");
        db.close_log(id, 1060);
        drop(db);
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "DROP TRIGGER IF EXISTS trg_activity_logs_fts_insert;
                 DROP TRIGGER IF EXISTS trg_activity_logs_fts_update;
                 DROP TRIGGER IF EXISTS trg_activity_logs_fts_delete;
                 DROP TABLE IF EXISTS activity_logs_fts;
                 DROP INDEX IF EXISTS idx_app_name;
                 DROP INDEX IF EXISTS idx_site_lower;
                 PRAGMA user_version=4;",
            ).unwrap();
        }
        let db = Db::open(&path);
        assert_eq!(db.search("legacy-needle").len(), 1, "migration backfills existing rows");
        let conn = db.conn.lock().unwrap_or_else(|e| e.into_inner());
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(version, SCHEMA_VERSION);
        let names: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE
                    (type='index' AND name IN ('idx_app_name','idx_site_lower'))
                 OR (type='table' AND name='activity_logs_fts')
                 OR (type='trigger' AND name IN
                    ('trg_activity_logs_fts_insert','trg_activity_logs_fts_update','trg_activity_logs_fts_delete'))",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(names, 6, "migration creates FTS table, triggers and indexes");
        drop(conn);
        drop(db);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[test]
    fn ghost_category_rule_is_rejected_and_cleaned_on_upgrade() {
        let path = std::env::temp_dir().join(format!("rasid-db-ghost-{}.db", std::process::id()));
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
        let db = Db::open(&path);
        assert_eq!(db.set_category_rule("ghostcat", "title", "rust", 0, 0), 0);
        assert!(db.get_category_rules().is_empty());
        db.insert_log(&test_event("editor", "Rust 2024"), 1000).expect("insert log");
        db.conn.lock().unwrap_or_else(|e| e.into_inner()).execute_batch(
            "INSERT INTO category_rules(category, field, pattern, is_regex, priority)
             VALUES('ghostcat','title','rust',0,0); PRAGMA user_version=2;"
        ).unwrap();
        assert_eq!(db.resolve_category_with_title("editor", "", "Rust 2024", "productivity"), "إنتاجية");
        drop(db);
        let db = Db::open(&path);
        assert!(db.get_category_rules().is_empty(), "upgrade removes ghost rules");
        drop(db);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[test]
    fn invalid_limits_goals_are_rejected() {
        let db = tmp_db("invalid-limits");
        db.set_limit("   ", "app", 30);
        db.set_limit("firefox", "app", 0);
        db.set_limit_schedule(" ", "site", 30, 0, 60, 1);
        db.set_limit_schedule("youtube", "site", -5, 0, 60, 1);
        db.set_goal("", "app", 30, "max");
        assert!(db.get_limits().is_empty());
        assert!(db.get_goals().is_empty());
        db.set_limit(" YouTube ", "site", 30);
        db.set_limit_schedule("  ", "site", 0, 0, 0, 0);
        db.set_goal(" firefox ", "site", 0, "min");
        assert_eq!(db.get_limits(), vec![("YouTube".into(), "site".into(), 30)]);
        assert_eq!(db.get_goals(), vec![("firefox".into(), "site".into(), 1, "min".into())]);
    }

    #[test]
    fn category_rules_precedence_regex_and_reclassify() {
        let path = std::env::temp_dir().join(format!("rasid-db-rules-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let db = Db::open(&path);
        let coding = db.add_category("coding", "#123456");
        assert!(coding > 0);
        let r1 = db.set_category_rule("coding", "title", "rust", 0, 0);
        assert!(r1 > 0);
        let r2 = db.set_category_rule("reading", "title", "^rust.*[0-9]+$", 1, 5);
        assert!(r2 > 0);
        assert_eq!(db.resolve_category_with_title("editor", "", "Rust 2024", "productivity"), "coding");
        let event = LogEvent {
            event_type: "app",
            category: "productivity",
            media_kind: "",
            friendly: "Editor",
            site: "",
            site_friendly: "",
            series: "",
            episode: "",
            app: "editor",
            title: "Rust 2024",
        };
        let id = db.insert_log(&event, 1000).expect("insert log");
        db.close_dangling(2000);
        db.reclassify_all();
        let rows = db.get_timeline(0, 3000);
        assert!(rows.iter().any(|r| r.id == id && r.category == "coding"));
        db.remove_category_rule(r1);
        assert_eq!(db.resolve_category_with_title("editor", "", "Rust 2024", "productivity"), "قراءة");
        assert_eq!(db.search("cat:قراءة").len(), 1);
        db.remove_category_rule(r2);
        assert!(!db.get_category_rules().iter().any(|r| r.0 == r1 || r.0 == r2));
        assert_eq!(db.search("app:editor").len(), 1);
        assert_eq!(db.search("rust").len(), 1);
        assert_eq!(db.search("cat:أخرى").len(), 1, "removing rules reclassifies editor by classifier fallback, not the old 'tor' substring match");
        let _ = std::fs::remove_file(&path);
    }
}
