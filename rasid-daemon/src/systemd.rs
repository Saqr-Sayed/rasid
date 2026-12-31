use std::path::PathBuf;

fn systemd_exec_arg(path: &str) -> String {
    let escaped = path.replace('%', "%%");
    if escaped.chars().any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '\\')) {
        format!("\"{}\"", escaped.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        escaped
    }
}

fn service_path() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| {
        dirs::home_dir().unwrap_or_default().join(".config")
    });
    base.join("systemd/user/rasid.service")
}

fn service_content() -> String {
    let exe = std::env::current_exe().unwrap_or_default();
    let parent = exe.parent().unwrap_or_else(|| std::path::Path::new("."));
    let daemon = parent.join("rasid-daemon");
    let exec = systemd_exec_arg(&daemon.to_string_lossy());
    format!(
        "[Unit]\nDescription=Rasid Activity Tracker\nAfter=default.target\n\n[Service]\nType=dbus\nBusName=com.saqr.rasid\nExecStart={exec}\nRestart=on-failure\nRestartSec=2\n\n[Install]\nWantedBy=default.target"
    )
}

fn needs_systemd_unit(autostart_enabled: bool, flatpak: bool) -> bool {
    !autostart_enabled && !flatpak
}

pub fn install() {
    // The XDG autostart entry is the primary login trigger; only install the
    // systemd unit as a fallback when no autostart entry exists, so a login
    // never starts the daemon twice. Flatpak uses `flatpak run` autostart.
    if !needs_systemd_unit(
        crate::autostart::autostart_enabled(),
        crate::autostart::is_flatpak(),
    ) {
        return;
    }
    let path = service_path();
    std::fs::create_dir_all(path.parent().unwrap()).ok();
    if !path.exists() {
        std::fs::write(&path, service_content()).ok();
    }
    // ponytail: enable only once; never `--now` — starting the service from
    // within the daemon deadlocks (service waits on D-Bus name, daemon waits on systemctl)
    let is_enabled = std::process::Command::new("systemctl")
        .args(["--user", "is-enabled", "rasid.service"])
        .output()
        .ok();
    let enabled = is_enabled
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "enabled")
        .unwrap_or(false);
    if !enabled {
        std::process::Command::new("systemctl")
            .args(["--user", "enable", "rasid.service"])
            .output()
            .ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flatpak_and_autostart_skip_systemd_unit() {
        assert!(needs_systemd_unit(false, false));
        assert!(!needs_systemd_unit(true, false));
        assert!(!needs_systemd_unit(false, true));
    }

    #[test]
    fn service_unit_targets_default_target() {
        let content = service_content();
        assert!(content.contains("After=default.target"));
        assert!(content.contains("WantedBy=default.target"));
        assert!(!content.contains("graphical-session"));
        assert!(!content.contains("BindsTo"));
    }

    #[test]
    fn exec_start_escapes_spaces_and_percent() {
        assert_eq!(systemd_exec_arg("/opt/My App/rasid-daemon"), "\"/opt/My App/rasid-daemon\"");
        assert_eq!(systemd_exec_arg("/tmp/100%/rasid-daemon"), "/tmp/100%%/rasid-daemon");
        assert_eq!(systemd_exec_arg("/usr/bin/rasid-daemon"), "/usr/bin/rasid-daemon");
    }
}
