//! Background scheduler for daily/weekly desktop summary notifications.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Local};
use rasid_core::db::Db;
use rasid_core::summary::{check_summary, mark_summary_sent, resolved_lang};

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

/// Check the schedule once; marks delivered only after the notification succeeds.
pub fn check_and_send(db: &Db, now: DateTime<Local>) -> bool {
    let Some((period, title, body)) = check_summary(db, now, resolved_lang(db)) else {
        return false;
    };
    match notify(&title, &body) {
        Ok(()) => {
            mark_summary_sent(db, now, period);
            true
        }
        Err(err) => {
            eprintln!("rasid-summary: notification failed: {err}");
            false
        }
    }
}

pub fn spawn_scheduler(db: Arc<Db>) {
    std::thread::spawn(move || loop {
        check_and_send(&db, Local::now());
        std::thread::sleep(Duration::from_secs(30));
    });
}
