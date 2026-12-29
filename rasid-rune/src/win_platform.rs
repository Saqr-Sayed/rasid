//! In-process Windows tracker, tray and power/session integration.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, Once, OnceLock};
use std::time::Duration;

use chrono::Local;
use rasid_core::db::Db;
use rasid_core::summary::{check_summary, resolved_lang};
use rasid_core::tracker::{run_tracker_loop, MediaMeta, SysEvents, WindowSource};
use rasid_core::unix_now;
use rasid_core::watcher::spawn_file_watcher;
use rune::{AppHandle, PowerEvent, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec, Tx};
use rune_notify::Notification;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
};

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
        let media = spawn_smtc_poller();
        spawn_summary_scheduler(db.clone());

        let tracker = std::thread::Builder::new()
            .name("rasid-tracker".into())
            .spawn(move || {
                run_tracker_loop(
                    db,
                    Win32Backend,
                    &sys,
                    &|app, title| media_hook(&media, app, title),
                    |_, _, _| {},
                );
            });
        if let Err(err) = tracker {
            eprintln!("rasid-win: tracker failed to start: {err}");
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
        eprintln!("rasid-win: summary scheduler failed to start: {err}");
    }
}

pub fn on_power(_: &mut State, event: PowerEvent, _: &mut Tx) {
    let input = match event {
        PowerEvent::ScreenLocked => PowerInput::Lock,
        PowerEvent::ScreenUnlocked => PowerInput::Unlock,
        PowerEvent::WillSleep => PowerInput::Sleep,
        PowerEvent::DidWake { user: true } => PowerInput::Wake,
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
            eprintln!("rasid-win: tray icon failed: {err}");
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
            eprintln!("rasid-win: tray failed: {err}");
            None
        }
    }
}

/// Cached SMTC playback sessions: (source app AUMID, title).
type MediaCache = Arc<Mutex<Vec<(String, String)>>>;

fn spawn_smtc_poller() -> MediaCache {
    let cache: MediaCache = Arc::new(Mutex::new(Vec::new()));
    let worker = cache.clone();
    let spawned = std::thread::Builder::new()
        .name("rasid-smtc".into())
        .spawn(move || {
            unsafe {
                let _ = windows::Win32::System::WinRT::RoInitialize(
                    windows::Win32::System::WinRT::RO_INIT_MULTITHREADED,
                );
            }
            loop {
                let mut current: Vec<(String, String)> = Vec::new();
                if let Ok(op) =
                    windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                {
                    if let Ok(mgr) = op.get() {
                        if let Ok(sess) = mgr.GetCurrentSession() {
                            if let Ok(aumid) = sess.SourceAppUserModelId() {
                                if let Ok(prop_op) = sess.TryGetMediaPropertiesAsync() {
                                    if let Ok(props) = prop_op.get() {
                                        if let Ok(title) = props.Title() {
                                            let title = title.to_string();
                                            if !title.is_empty() {
                                                current.push((aumid.to_string(), title));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                *cache.lock().unwrap_or_else(|e| e.into_inner()) = current;
                std::thread::sleep(Duration::from_secs(3));
            }
        });
    if let Err(err) = spawned {
        eprintln!("rasid-win: SMTC poller failed to start: {err}");
    }
    worker
}

fn media_hook(cache: &MediaCache, app: &str, _title: &str) -> Option<MediaMeta> {
    let lower = app.to_lowercase();
    let app_base = lower.strip_suffix(".exe").unwrap_or(&lower);
    if app_base.is_empty() {
        return None;
    }
    let list = cache.lock().unwrap_or_else(|e| e.into_inner());
    for (aumid, title) in list.iter() {
        if aumid.to_lowercase().contains(app_base) {
            return Some(MediaMeta {
                title: Some(title.clone()),
                mime: None,
            });
        }
    }
    None
}

struct Win32Backend;

impl WindowSource for Win32Backend {
    fn active_window(&mut self) -> (String, String) {
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.is_null() {
                return (String::new(), String::new());
            }

            let mut title_buf = [0u16; 1024];
            let n = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32);
            let title = if n > 0 {
                String::from_utf16_lossy(&title_buf[..n as usize])
            } else {
                String::new()
            };

            let mut pid: u32 = 0;
            GetWindowThreadProcessId(hwnd, &mut pid);
            (process_name(pid), title)
        }
    }

    fn idle_seconds(&mut self) -> Option<u64> {
        rune::system_idle_time().map(|duration| duration.as_secs())
    }
}

fn process_name(pid: u32) -> String {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return String::new();
        }
        let mut buf = [0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size);
        CloseHandle(handle);
        if ok == 0 || size == 0 {
            return String::new();
        }
        let path = String::from_utf16_lossy(&buf[..size as usize]);
        std::path::Path::new(&path)
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

fn record_boot_login(db: &Db) {
    let up = unsafe { GetTickCount64() } as i64 / 1000;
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
