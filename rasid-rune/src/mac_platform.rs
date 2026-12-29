#![cfg(target_os = "macos")]
//! In-process macOS tracker, tray and power/session integration.

use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex, Once, OnceLock};
use std::time::Duration;

use chrono::Local;
use rasid_core::db::Db;
use rasid_core::summary::{check_summary, resolved_lang};
use rasid_core::tracker::{run_tracker_loop, MediaMeta, MediaMime, SysEvents, WindowSource};
use rasid_core::unix_now;
use rasid_core::watcher::spawn_file_watcher;
use rune::{AppHandle, PowerEvent, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec, Tx};
use rune_notify::Notification;
use rune_objc::app_kit::{NSRunningApplication, NSWorkspace};
use rune_objc::cf::NSString;
use rune_objc::foundation::NSProcessInfo;
use rune_objc::{msg_send, AnyObject, Retained};

use crate::logic::mac_media::parse_now_playing;
use crate::logic::power::{PowerInput, PowerState};
use crate::{State, APP_ID};

static DB: OnceLock<Arc<Db>> = OnceLock::new();
static SYS: OnceLock<Arc<SysEvents>> = OnceLock::new();
static POWER: Mutex<PowerState> = Mutex::new(PowerState::new());
static STARTED: Once = Once::new();

pub fn start() {
    STARTED.call_once(|| {
        let db = Arc::new(Db::new());
        db.backfill_sites();
        db.close_dangling(unix_now());
        record_boot_login(&db);
        let _ = DB.set(db.clone());
        let sys = Arc::new(SysEvents::new());
        let _ = SYS.set(sys.clone());

        spawn_file_watcher(db.clone(), watched_dirs());
        let media = spawn_media_poller();
        spawn_summary_scheduler(db.clone());

        let tracker = std::thread::Builder::new()
            .name("rasid-tracker".into())
            .spawn(move || {
                run_tracker_loop(
                    db,
                    MacWindowSource,
                    &sys,
                    &|app, title| media_hook(&media, app, title),
                    |_, _, _| {},
                );
            });
        if let Err(err) = tracker {
            eprintln!("rasid-mac: tracker failed to start: {err}");
        }
    });
}

fn watched_dirs() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = [
        dirs::desktop_dir(),
        dirs::document_dir(),
        dirs::download_dir(),
        dirs::picture_dir(),
        dirs::video_dir(),
        dirs::audio_dir(),
    ]
    .into_iter()
    .flatten()
    .filter(|path| path.is_dir())
    .collect();
    paths.sort();
    paths.dedup();
    paths
}

fn record_boot_login(db: &Db) {
    let up = NSProcessInfo::process_info().system_uptime() as i64;
    let boot_time = unix_now() - up;
    match db.get_setting("last_boot") {
        Some(s) if s == boot_time.to_string() => {}
        _ => {
            db.insert_system_event("boot", "", boot_time, Some(boot_time));
            db.insert_system_event("login", "", unix_now(), Some(unix_now()));
            db.set_setting("last_boot", &boot_time.to_string());
        }
    }
}

fn frontmost_app() -> Option<(String, i32)> {
    let workspace = NSWorkspace::shared_workspace();
    let raw: *mut NSRunningApplication =
        unsafe { msg_send![workspace.as_objc_ptr(), frontmostApplication] };
    let app = unsafe { Retained::retain_raw(raw) }?;
    let pid = app.process_identifier();
    let bundle_id = app
        .bundle_identifier()
        .map(|id| id.to_string_utf8())
        .filter(|id| !id.is_empty());
    let name = localized_name(&app);
    let app_id = bundle_id.or(name).unwrap_or_else(|| format!("pid-{pid}"));
    Some((app_id, pid))
}

fn localized_name(app: &NSRunningApplication) -> Option<String> {
    let raw: *const AnyObject = unsafe { msg_send![app.as_objc_ptr(), localizedName] };
    let name = unsafe { NSString::retain_ptr(raw) }?;
    Some(name.to_string_utf8())
}

struct MacWindowSource;

impl WindowSource for MacWindowSource {
    fn active_window(&mut self) -> (String, String) {
        match frontmost_app() {
            Some((app, pid)) => (app, crate::mac_window::focused_window_title(pid)),
            None => (String::new(), String::new()),
        }
    }

    fn idle_seconds(&mut self) -> Option<u64> {
        rune::system_idle_time().map(|d| d.as_secs())
    }
}

type MediaCache = Arc<Mutex<Vec<(String, String)>>>;

const MEDIA_SCRIPT: &str = r#"
if application "Music" is running then
  tell application "Music"
    if player state is playing then
      return "com.apple.Music" & tab & (name of current track as text)
    end if
  end tell
end if
if application "Spotify" is running then
  tell application "Spotify"
    if player state is playing then
      return "com.spotify.client" & tab & (name of current track as text)
    end if
  end tell
end if
"#;

fn spawn_media_poller() -> MediaCache {
    let cache: MediaCache = Arc::new(Mutex::new(Vec::new()));
    let worker = cache.clone();
    let spawned = std::thread::Builder::new()
        .name("rasid-mac-media".into())
        .spawn(move || loop {
            let entries = Command::new("/usr/bin/osascript")
                .arg("-e")
                .arg(MEDIA_SCRIPT)
                .output()
                .ok()
                .filter(|out| out.status.success())
                .map(|out| parse_now_playing(&String::from_utf8_lossy(&out.stdout)))
                .unwrap_or_default();
            *worker.lock().unwrap_or_else(|e| e.into_inner()) = entries;
            std::thread::sleep(Duration::from_secs(3));
        });
    if let Err(err) = spawned {
        eprintln!("rasid-mac: media poller failed to start: {err}");
    }
    cache
}

fn media_hook(cache: &Mutex<Vec<(String, String)>>, app: &str, _: &str) -> Option<MediaMeta> {
    let cache = cache.lock().unwrap_or_else(|e| e.into_inner());
    let (_, title) = cache.iter().find(|(id, _)| id.eq_ignore_ascii_case(app))?;
    Some(MediaMeta {
        title: Some(title.clone()),
        mime: Some(MediaMime::Audio),
    })
}

fn spawn_summary_scheduler(db: Arc<Db>) {
    let worker = std::thread::Builder::new()
        .name("rasid-summary".into())
        .spawn(move || loop {
            if let Some((title, body)) = check_summary(&db, Local::now(), resolved_lang(&db)) {
                let notification = Notification::new("summary", title)
                    .body(body)
                    .group("summary")
                    .sound(true);
                rune_notify::post(&notification);
            }
            std::thread::sleep(Duration::from_secs(30));
        });
    if let Err(err) = worker {
        eprintln!("rasid-mac: summary scheduler failed to start: {err}");
    }
}

pub fn on_power(_: &mut State, event: PowerEvent, _: &mut Tx) {
    let input = match event {
        PowerEvent::ScreenLocked => PowerInput::Lock,
        PowerEvent::ScreenUnlocked => PowerInput::Unlock,
        PowerEvent::WillSleep => PowerInput::Sleep,
        PowerEvent::DidWake { user: true } => PowerInput::Wake,
        PowerEvent::SessionInactive => PowerInput::SessionInactive,
        PowerEvent::SessionActive => PowerInput::SessionActive,
        _ => return,
    };
    let kind = {
        let mut state = POWER.lock().unwrap_or_else(|e| e.into_inner());
        state.apply(input)
    };
    if let Some(kind) = kind {
        if let Some(sys) = SYS.get() {
            sys.push(kind, unix_now());
        }
    }
}

pub fn on_quit(_: &mut State, _: &mut Tx) {
    let kind = if rune::session_ending() {
        "power_off"
    } else {
        "logout"
    };
    let now = unix_now();
    let db = DB.get().cloned().unwrap_or_else(|| Arc::new(Db::new()));
    db.close_dangling(now);
    db.insert_system_event(kind, "", now, Some(now));
}

pub fn spawn_tray(handle: AppHandle<State>) -> Option<Tray> {
    let setting = crate::data::saved_preferences(&crate::data::local_db_path())
        .0
        .unwrap_or_default();
    let lang = crate::i18n::resolve_lang(&setting);
    let icon = match TrayIcon::from_png_resized(include_bytes!("../assets/icon.png"), 32) {
        Ok(icon) => icon,
        Err(err) => {
            eprintln!("rasid-mac: tray icon failed: {err}");
            return None;
        }
    };
    let spec = TraySpec::new(APP_ID, "راصد", icon)
        .tooltip("راصد")
        .menu(vec![
            TrayItem::action("open", crate::i18n::t(lang, "tray.open")),
            TrayItem::Separator,
            TrayItem::action("quit", crate::i18n::t(lang, "tray.quit")),
        ]);
    match Tray::new(spec, move |event| match event {
        TrayEvent::Activate { token } => match token {
            Some(token) => handle.activate(token),
            None => handle.open(),
        },
        TrayEvent::Menu(id) => match id.as_str() {
            "open" => handle.open(),
            "quit" => handle.quit(),
            _ => {}
        },
        _ => {}
    }) {
        Ok(tray) => Some(tray),
        Err(err) => {
            eprintln!("rasid-mac: tray failed: {err}");
            None
        }
    }
}
