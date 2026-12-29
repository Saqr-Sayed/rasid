//! Shared desktop tray setup (Windows, macOS, Linux). Rune uses native tray
//! APIs on Windows/macOS and StatusNotifierItem over D-Bus on Linux, so there
//! is no external appindicator dependency.

use rune::{AppHandle, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};

use crate::{State, APP_ID};

pub fn spawn_tray(handle: AppHandle<State>) -> Option<Tray> {
    let setting = crate::data::saved_preferences(&crate::data::local_db_path())
        .0
        .unwrap_or_default();
    let lang = crate::i18n::resolve_lang(&setting);
    let icon = match TrayIcon::from_png_resized(include_bytes!("../assets/icon.png"), 32) {
        Ok(icon) => icon,
        Err(err) => {
            eprintln!("rasid: tray icon failed: {err}");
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
            eprintln!("rasid: tray failed: {err}");
            None
        }
    }
}
