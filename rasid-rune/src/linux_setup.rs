use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const EXTENSION_JS: &str = include_str!("../../packaging/rasid@saqr/extension.js");
const EXTENSION_METADATA: &str = include_str!("../../packaging/rasid@saqr/metadata.json");
const KWIN_JS: &str = include_str!("../../packaging/kwin-rasid/contents/code/main.js");
const KWIN_METADATA: &str = include_str!("../../packaging/kwin-rasid/metadata.json");

fn xdg_data_home(home: impl AsRef<std::path::Path>) -> std::path::PathBuf {
    match std::env::var_os("XDG_DATA_HOME") {
        Some(v) if !v.is_empty() => std::path::PathBuf::from(v),
        _ => home.as_ref().join(".local/share"),
    }
}

fn xdg_config_home(home: impl AsRef<std::path::Path>) -> std::path::PathBuf {
    match std::env::var_os("XDG_CONFIG_HOME") {
        Some(v) if !v.is_empty() => std::path::PathBuf::from(v),
        _ => home.as_ref().join(".config"),
    }
}

fn session_hints() -> String {
    let mut hints = [
        std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
        std::env::var("DESKTOP_SESSION").unwrap_or_default(),
    ]
    .join(" ");
    hints = hints.to_ascii_lowercase();
    hints
}

fn is_gnome_session(hints: &str) -> bool {
    hints.contains("gnome") || hints.contains("ubuntu")
}

fn is_kde_session(hints: &str) -> bool {
    hints.contains("kde") || hints.contains("plasma")
}

fn needs_relogin(is_gnome: bool, extension_loaded: bool) -> bool {
    is_gnome && !extension_loaded
}

fn write_file_if_changed(path: &Path, content: &str) -> bool {
    if fs::read_to_string(path).ok().as_deref() == Some(content) {
        return false;
    }
    if let Some(parent) = path.parent() {
        if fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    fs::write(path, content).is_ok()
}

fn install_gnome_extension(home: &Path) -> bool {
    let dir = xdg_data_home(&home).join("gnome-shell/extensions/rasid@saqr");
    let meta = write_file_if_changed(&dir.join("metadata.json"), EXTENSION_METADATA);
    let js = write_file_if_changed(&dir.join("extension.js"), EXTENSION_JS);
    meta || js
}

fn install_kwin_script(home: &Path) -> bool {
    let dir = xdg_data_home(&home).join("kwin/scripts/kwin-rasid");
    let meta = write_file_if_changed(&dir.join("metadata.json"), KWIN_METADATA);
    let js = write_file_if_changed(&dir.join("contents/code/main.js"), KWIN_JS);
    meta || js
}

fn enable_kwinrc(home: &Path) -> bool {
    let path = xdg_config_home(&home).join("kwinrc");
    let mut lines: Vec<String> = fs::read_to_string(&path)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect();
    match lines.iter().position(|l| l.trim() == "[Plugins]") {
        Some(header) => {
            let end = lines
                .iter()
                .enumerate()
                .skip(header + 1)
                .find(|(_, l)| l.trim().starts_with('[') && l.trim().ends_with(']'))
                .map(|(i, _)| i)
                .unwrap_or(lines.len());
            if let Some(key) = (header + 1..end)
                .find(|&i| lines[i].trim().starts_with("kwin-rasidEnabled="))
            {
                lines[key] = "kwin-rasidEnabled=true".to_string();
            } else {
                lines.insert(header + 1, "kwin-rasidEnabled=true".to_string());
            }
        }
        None => {
            if !lines.is_empty() {
                lines.push(String::new());
            }
            lines.push("[Plugins]".to_string());
            lines.push("kwin-rasidEnabled=true".to_string());
        }
    }
    let mut content = lines.join("\n");
    content.push('\n');
    write_file_if_changed(&path, &content)
}

fn enable_kwin_script(home: &Path, conn: Option<&zbus::blocking::Connection>) {
    let mut configured = false;
    for tool in ["kwriteconfig6", "kwriteconfig5"] {
        let ok = Command::new(tool)
            .args([
                "--file",
                "kwinrc",
                "--group",
                "Plugins",
                "--key",
                "kwin-rasidEnabled",
                "true",
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            configured = true;
            break;
        }
    }
    if !configured {
        let _ = enable_kwinrc(home);
    }
    let mut reconfigured = false;
    for tool in ["qdbus6", "qdbus"] {
        let ok = Command::new(tool)
            .args(["org.kde.KWin", "/KWin", "reconfigure"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            reconfigured = true;
            break;
        }
    }
    if !reconfigured {
        if let Some(conn) = conn {
            if let Ok(bus) = zbus::names::BusName::from_static_str("org.kde.KWin") {
                if let Ok(iface) = zbus::names::InterfaceName::from_static_str("org.kde.KWin") {
                    let _ = conn.call_method(Some(bus), "/KWin", Some(iface), "reconfigure", &());
                }
            }
        }
    }
}

fn bus_name_owned(conn: &zbus::blocking::Connection, name: &str) -> bool {
    let bus = zbus::names::BusName::from_static_str("org.freedesktop.DBus").unwrap();
    let iface = zbus::names::InterfaceName::from_static_str("org.freedesktop.DBus").unwrap();
    conn.call_method(Some(bus), "/org/freedesktop/DBus", Some(iface), "NameHasOwner", &(name,))
        .ok()
        .and_then(|reply| reply.body().deserialize::<bool>().ok())
        .unwrap_or(false)
}

fn call_gnome_extension_method(conn: &zbus::blocking::Connection, method: &str, uuid: &str) -> bool {
    let Ok(bus) = zbus::names::BusName::from_static_str("org.gnome.Shell.Extensions") else {
        return false;
    };
    let Ok(iface) = zbus::names::InterfaceName::from_static_str("org.gnome.Shell.Extensions") else {
        return false;
    };
    conn.call_method(
        Some(bus),
        "/org/gnome/Shell/Extensions",
        Some(iface),
        method,
        &(uuid,),
    )
    .is_ok()
}

fn enable_gnome_extension(conn: Option<&zbus::blocking::Connection>) -> bool {
    if let Some(conn) = conn {
        if call_gnome_extension_method(conn, "EnableExtension", "rasid@saqr") {
            return true;
        }
    }
    Command::new("gnome-extensions")
        .args(["enable", "rasid@saqr"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn first_existing_daemon(candidates: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    candidates.into_iter().find(|p| p.is_file())
}

fn find_daemon_binary() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(path) = std::env::var_os("RASID_DAEMON_BIN") {
        candidates.push(PathBuf::from(path));
    }
    if let Ok(cur) = std::env::current_exe() {
        candidates.push(cur.with_file_name("rasid-daemon"));
    }
    if let Some(paths) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&paths).map(|d| d.join("rasid-daemon")));
    }
    first_existing_daemon(candidates)
}

enum AutostartAction {
    RunInstall,
    MarkOnly,
    Skip,
}

fn autostart_plan(marker: bool, autostart_exists: bool, daemon_available: bool) -> AutostartAction {
    if marker {
        AutostartAction::Skip
    } else if autostart_exists {
        AutostartAction::MarkOnly
    } else if daemon_available {
        AutostartAction::RunInstall
    } else {
        AutostartAction::Skip
    }
}

fn autostart_marker(home: &Path) -> PathBuf {
    xdg_data_home(&home).join("rasid/autostart_initialized")
}

fn write_marker(home: &Path) {
    let marker = autostart_marker(home);
    if let Some(parent) = marker.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(marker, "1");
}

fn ensure_autostart(home: &Path, daemon: Option<&Path>) {
    let marker = autostart_marker(home);
    let autostart = xdg_config_home(&home).join("autostart/rasid.desktop");
    match autostart_plan(marker.exists(), autostart.exists(), daemon.is_some()) {
        AutostartAction::RunInstall => {
            if let Some(daemon) = daemon {
                let _ = Command::new(daemon)
                    .arg("--install")
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
            if autostart.exists() {
                write_marker(home);
            }
        }
        AutostartAction::MarkOnly => write_marker(home),
        AutostartAction::Skip => {}
    }
}

fn daemon_running(conn: Option<&zbus::blocking::Connection>) -> bool {
    let Some(conn) = conn else { return false };
    bus_name_owned(conn, "com.saqr.rasid.Daemon") || bus_name_owned(conn, "com.saqr.rasid")
}

fn ensure_daemon_running(home: &Path, conn: Option<&zbus::blocking::Connection>) {
    let daemon = find_daemon_binary();
    ensure_autostart(home, daemon.as_deref());
    if daemon_running(conn) {
        return;
    }
    let Some(daemon) = daemon else { return };
    let spawned = Command::new(&daemon)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok();
    if !spawned {
        return;
    }
    for _ in 0..20 {
        if daemon_running(conn) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn notify_gnome_relogin() {
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(400));
        let setting = crate::data::saved_preferences(&crate::data::local_db_path())
            .0
            .unwrap_or_default();
        let lang = crate::i18n::resolve_lang(&setting);
        let title = crate::i18n::t(lang, "app.brand");
        let body = crate::i18n::t(lang, "setup.gnome_relogin");
        let notification = rune_notify::Notification::new("setup:gnome-relogin", title)
            .body(body)
            .group("setup")
            .sound(true);
        let _ = rune_notify::post(&notification);
    });
}

/// Self-setup on Linux launch: install/enable the bundled desktop integration,
/// ensure daemon running + XDG autostart, and notify if GNOME needs a relogin.
pub fn ensure_launch_setup() -> bool {
    let home = dirs::home_dir().or_else(|| std::env::var_os("HOME").map(PathBuf::from));
    let hints = session_hints();
    let conn = zbus::blocking::Connection::session().ok();
    let gnome_shell = conn
        .as_ref()
        .map(|c| bus_name_owned(c, "org.gnome.Shell.Extensions"))
        .unwrap_or(false);
    let gnome = is_gnome_session(&hints) || gnome_shell;
    let mut relogin = false;

    if gnome {
        if let Some(home) = home.as_deref() {
            let changed = install_gnome_extension(home);
            let loaded_before = conn
                .as_ref()
                .map(|c| bus_name_owned(c, "com.saqr.rasid.WindowSource"))
                .unwrap_or(false);
            if changed && loaded_before {
                if let Some(c) = conn.as_ref() {
                    let _ = call_gnome_extension_method(c, "ReloadExtension", "rasid@saqr");
                }
            }
            if !loaded_before || changed {
                enable_gnome_extension(conn.as_ref());
            }
            if conn.is_some() {
                std::thread::sleep(Duration::from_millis(250));
            }
            let loaded_after = conn
                .as_ref()
                .map(|c| bus_name_owned(c, "com.saqr.rasid.WindowSource"))
                .unwrap_or(false);
            relogin = needs_relogin(gnome, loaded_after);
        }
    }

    if is_kde_session(&hints) {
        if let Some(home) = home.as_deref() {
            let _ = install_kwin_script(home);
            enable_kwin_script(home, conn.as_ref());
        }
    }

    if let Some(home) = home.as_deref() {
        ensure_daemon_running(home, conn.as_ref());
    }

    if relogin {
        notify_gnome_relogin();
    }
    relogin
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_home(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rasid-linux-setup-test-{}-{tag}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn install_gnome_extension_writes_and_updates_on_change() {
        let home = tmp_home("gnome");
        assert!(install_gnome_extension(&home));
        assert!(!install_gnome_extension(&home));
        let dir = xdg_data_home(&home).join("gnome-shell/extensions/rasid@saqr");
        assert_eq!(fs::read_to_string(dir.join("extension.js")).unwrap(), EXTENSION_JS);
        assert_eq!(fs::read_to_string(dir.join("metadata.json")).unwrap(), EXTENSION_METADATA);
        fs::write(dir.join("extension.js"), "old").unwrap();
        assert!(install_gnome_extension(&home));
        assert_eq!(fs::read_to_string(dir.join("extension.js")).unwrap(), EXTENSION_JS);
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn install_kwin_script_writes_bundled_files() {
        let home = tmp_home("kwin");
        assert!(install_kwin_script(&home));
        assert!(!install_kwin_script(&home));
        let dir = xdg_data_home(&home).join("kwin/scripts/kwin-rasid");
        assert_eq!(fs::read_to_string(dir.join("metadata.json")).unwrap(), KWIN_METADATA);
        assert_eq!(
            fs::read_to_string(dir.join("contents/code/main.js")).unwrap(),
            KWIN_JS
        );
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn session_detection_covers_gnome_and_kde() {
        assert!(is_gnome_session("ubuntu:gnome"));
        assert!(!is_gnome_session("kde"));
        assert!(is_kde_session("plasma"));
        assert!(is_kde_session("kde"));
        assert!(!is_kde_session("x11"));
    }

    #[test]
    fn relogin_needed_only_for_gnome_without_loaded_extension() {
        assert!(needs_relogin(true, false));
        assert!(!needs_relogin(true, true));
        assert!(!needs_relogin(false, false));
    }

    #[test]
    fn autostart_plan_runs_once_and_respects_existing_or_disabled_state() {
        assert!(matches!(
            autostart_plan(false, false, true),
            AutostartAction::RunInstall
        ));
        assert!(matches!(
            autostart_plan(false, true, false),
            AutostartAction::MarkOnly
        ));
        assert!(matches!(
            autostart_plan(false, false, false),
            AutostartAction::Skip
        ));
        assert!(matches!(
            autostart_plan(true, false, true),
            AutostartAction::Skip
        ));
    }

    #[test]
    fn first_existing_daemon_prefers_env_override_then_sibling() {
        let dir = tmp_home("daemon");
        let env_bin = dir.join("stable-daemon");
        fs::write(&env_bin, "").unwrap();
        let siblings = dir.join("rasid-daemon");
        fs::write(&siblings, "").unwrap();
        assert_eq!(
            first_existing_daemon([dir.join("missing"), env_bin.clone(), siblings.clone()]),
            Some(env_bin.clone())
        );
        assert_eq!(first_existing_daemon([dir.join("missing")]), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn enable_kwinrc_creates_and_updates_plugins_section() {
        let home = tmp_home("kwinrc");
        assert!(enable_kwinrc(&home));
        let path = xdg_config_home(&home).join("kwinrc");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "[Plugins]\nkwin-rasidEnabled=true\n"
        );
        fs::write(
            &path,
            "[Plugins]\nkwin-rasidEnabled=false\nfoo=bar\n\n[Other]\nx=1\n",
        )
        .unwrap();
        assert!(enable_kwinrc(&home));
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "[Plugins]\nkwin-rasidEnabled=true\nfoo=bar\n\n[Other]\nx=1\n"
        );
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn ensure_autostart_marks_existing_install_without_running_daemon() {
        let home = tmp_home("marker");
        let autostart = xdg_config_home(&home).join("autostart/rasid.desktop");
        fs::create_dir_all(autostart.parent().unwrap()).unwrap();
        fs::write(&autostart, "existing").unwrap();
        ensure_autostart(&home, None);
        assert!(autostart_marker(&home).exists());
        let _ = fs::remove_dir_all(&home);
    }
}
