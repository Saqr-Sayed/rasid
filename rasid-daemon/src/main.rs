#[cfg(target_os = "linux")]
mod autostart;
#[cfg(target_os = "linux")]
mod backends;
#[cfg(target_os = "linux")]
mod dbus_api;
#[cfg(target_os = "linux")]
mod logind;
#[cfg(target_os = "linux")]
mod mpris;
#[cfg(target_os = "linux")]
mod summary;
#[cfg(target_os = "linux")]
mod systemd;

#[cfg(target_os = "linux")]
use std::path::PathBuf;
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "linux")]
use std::sync::Arc;

#[cfg(target_os = "linux")]
use backends::wait_for_backend;
#[cfg(target_os = "linux")]
use rasid_core::db::Db;
#[cfg(target_os = "linux")]
use rasid_core::tracker::{run_tracker_loop_until, unix_now, SysEvents};
#[cfg(target_os = "linux")]
use rasid_core::watcher::spawn_file_watcher;

/// Handles `rasid-daemon --install` / `--uninstall` (autostart .desktop entry).
/// Returns true when a flag was consumed and the daemon must exit.
#[cfg(target_os = "linux")]
fn handle_install_flags() -> bool {
    let flag = std::env::args().nth(1);
    match flag.as_deref() {
        Some("--install") => {
            match autostart::install_autostart() {
                Ok(()) => println!("autostart installed"),
                Err(e) => {
                    eprintln!("autostart install failed: {e}");
                    std::process::exit(1);
                }
            }
            true
        }
        Some("--uninstall") => {
            match autostart::uninstall_autostart() {
                Ok(()) => println!("autostart removed"),
                Err(e) => {
                    eprintln!("autostart uninstall failed: {e}");
                    std::process::exit(1);
                }
            }
            true
        }
        _ => false,
    }
}

/// System boot time in unix seconds, from /proc/stat. 0 on any failure.
#[cfg(target_os = "linux")]
fn boot_time() -> i64 {
    let Ok(stat) = std::fs::read_to_string("/proc/stat") else {
        return 0;
    };
    for line in stat.lines() {
        if let Some(rest) = line.strip_prefix("btime ") {
            return rest.trim().parse().unwrap_or(0);
        }
    }
    0
}

/// مراقبة مجلدات XDG للمستخدم (Desktop/Documents/Downloads/Pictures/Videos/Music)
/// عبر المراقب المشترك في rasid-core (يستخدمه أيضاً مسار ويندوز داخل التطبيق).
#[cfg(target_os = "linux")]
fn watch_files(db: Arc<Db>) {
    let home = dirs::home_dir().unwrap_or_default();
    let dirs: Vec<PathBuf> = [
        "Desktop",
        "Documents",
        "Downloads",
        "Pictures",
        "Videos",
        "Music",
    ]
    .iter()
    .map(|d| home.join(d))
    .filter(|d| d.is_dir())
    .collect();
    spawn_file_watcher(db, dirs);
}

#[cfg(target_os = "linux")]
#[tokio::main]
async fn main() {
    if handle_install_flags() {
        return;
    }
    println!("Rasid daemon starting...");
    systemd::install();

    let db = Arc::new(Db::new());
    db.close_dangling(unix_now());

    let btime = boot_time();
    let last_boot = db.get_setting("last_boot").unwrap_or_default();
    if btime > 0 {
        if last_boot != btime.to_string() {
            let _ = db.insert_system_event("boot", "", btime, Some(btime));
            let _ = db.insert_system_event("login", "", unix_now(), Some(unix_now()));
            db.set_setting("last_boot", &btime.to_string());
        }
    } else if last_boot.is_empty() {
        // Unknown boot time: record one login without persisting "0" as a fake boot id.
        let _ = db.insert_system_event("login", "", unix_now(), Some(unix_now()));
        db.set_setting("last_boot", "unknown");
    }

    let shutdown = Arc::new(AtomicBool::new(false));
    let sys = Arc::new(SysEvents::new());
    logind::spawn_listener(sys.clone(), shutdown.clone());

    watch_files(db.clone());
    summary::spawn_scheduler(db.clone());

    let (_conn, tracker, kde_cache) = dbus_api::serve(db.clone()).await.unwrap();

    let tracker_stop = Arc::new(AtomicBool::new(false));
    let tracker_stop_thread = tracker_stop.clone();
    let handle = tokio::runtime::Handle::current();
    let db2 = db.clone();
    let sys2 = sys.clone();
    let tracker_thread = std::thread::spawn(move || {
        let backend = wait_for_backend(kde_cache);
        run_tracker_loop_until(
            db2,
            backend,
            &sys2,
            &|app, _| mpris::probe(app),
            move |app, title, now| {
                let handle = handle.clone();
                let app = app.to_string();
                let title = title.to_string();
                handle.block_on(async {
                    if let Err(e) = tracker.emit_window_changed(&app, &title, now).await {
                        eprintln!("window_changed signal failed: {e}");
                    }
                });
            },
            tracker_stop_thread,
        );
    });

    let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .expect("sigterm handler");
    tokio::select! {
        _ = sigterm.recv() => {
            tracker_stop.store(true, Ordering::Relaxed);
            let _ = tracker_thread.join();
            let now = unix_now();
            db.close_dangling(now);
            let kind = if shutdown.load(Ordering::Relaxed) { "power_off" } else { "logout" };
            let _ = db.insert_system_event(kind, "", now, Some(now));
            println!("rasid daemon exiting ({kind})");
        }
        _ = std::future::pending::<()>() => {}
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("rasid-daemon is only supported on Linux");
    std::process::exit(1);
}
