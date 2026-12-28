//! Background scheduler for daily/weekly desktop summary notifications.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Local};
use rasid_core::db::Db;
use rasid_core::summary::{format_summary, schedule_due, summary_range, SummaryData};

fn resolved_lang(db: &Db) -> &'static str {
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

fn notify(title: &str, body: &str) -> Result<(), String> {
    let conn = zbus::blocking::Connection::session().map_err(|e| e.to_string())?;
    let proxy = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.Notifications",
        "/org/freedesktop/Notifications",
        "org.freedesktop.Notifications",
    )
    .map_err(|e| e.to_string())?;
    let mut hints: HashMap<&str, zvariant::Value<'_>> = HashMap::new();
    hints.insert("desktop-entry", zvariant::Value::from("com.saqr.rasid"));
    proxy
        .call_method(
            "Notify",
            &(
                "Rasid",
                0u32,
                "com.saqr.rasid",
                title,
                body,
                Vec::<&str>::new(),
                hints,
                -1i32,
            ),
        )
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Check the schedule once; returns true when a summary notification was attempted.
pub fn check_and_send(db: &Db, now: DateTime<Local>) -> bool {
    let frequency = db.get_setting("summary_frequency").unwrap_or_default();
    let last_sent = db.get_setting("summary_last_sent").unwrap_or_default();
    let Some(period) = schedule_due(&frequency, now, &last_sent) else {
        return false;
    };
    let (from, to) = summary_range(period, now);
    let data = SummaryData {
        period,
        total_secs: db.activity_total(from, to),
        top_app: db.get_report(from, to, "app").into_iter().next().map(|(name, _)| name),
        top_category: db.get_report(from, to, "category").into_iter().next().map(|(name, _)| name),
    };
    let (title, body) = format_summary(&data, resolved_lang(db));
    if let Err(err) = notify(&title, &body) {
        eprintln!("rasid-summary: notification failed: {err}");
    }
    db.set_setting("summary_last_sent", &now.format("%Y-%m-%d").to_string());
    true
}

pub fn spawn_scheduler(db: Arc<Db>) {
    std::thread::spawn(move || loop {
        check_and_send(&db, Local::now());
        std::thread::sleep(Duration::from_secs(30));
    });
}
