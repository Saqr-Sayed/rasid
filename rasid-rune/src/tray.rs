use std::sync::Arc;
use std::time::Duration;

use rune::{AppHandle, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};

use crate::{State, APP_ID};

fn tray_menu(lang: crate::i18n::Lang) -> Vec<TrayItem> {
    vec![
        TrayItem::action("open", crate::i18n::t(lang, "tray.open")),
        TrayItem::Separator,
        TrayItem::action("quit", crate::i18n::t(lang, "tray.quit")),
    ]
}

pub fn spawn_tray(handle: AppHandle<State>) -> Option<Arc<Tray>> {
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
        .menu(tray_menu(lang));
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
        Ok(tray) => {
            let tray = Arc::new(tray);
            let weak = Arc::downgrade(&tray);
            std::thread::spawn(move || {
                let mut last = lang;
                loop {
                    std::thread::sleep(Duration::from_secs(5));
                    let Some(tray) = weak.upgrade() else { break };
                    let setting = crate::data::saved_preferences(&crate::data::local_db_path())
                        .0
                        .unwrap_or_default();
                    let next = crate::i18n::resolve_lang(&setting);
                    if next != last {
                        last = next;
                        tray.set_menu(tray_menu(last));
                    }
                }
            });
            Some(tray)
        }
        Err(err) => {
            eprintln!("rasid: tray failed: {err}");
            None
        }
    }
}
