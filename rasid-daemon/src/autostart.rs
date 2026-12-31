use std::path::{Path, PathBuf};

pub fn autostart_path() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join(".config")).join("autostart/rasid.desktop")
}

pub fn escape_exec_arg(arg: &str) -> String {
    let escaped = arg.replace('%', "%%");
    if escaped.chars().any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '\\' | '$' | '`')) {
        format!("\"{}\"", escaped.replace('\\', "\\\\").replace('"', "\\\"").replace('$', "\\$").replace('`', "\\`"))
    } else {
        escaped
    }
}

fn desktop_exec(exe: &str) -> String {
    if let Some(rest) = exe.strip_prefix("flatpak run ") {
        let mut out = vec!["flatpak".to_string(), "run".to_string()];
        for token in rest.split_whitespace() {
            out.push(escape_exec_arg(token));
        }
        out.join(" ")
    } else {
        escape_exec_arg(exe)
    }
}

fn desktop_content(exe: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Rasid\nExec={}\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n",
        desktop_exec(exe)
    )
}

fn current_exe() -> String {
    std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn flatpak_id() -> Option<String> {
    if let Ok(id) = std::env::var("FLATPAK_ID") {
        if !id.is_empty() {
            return Some(id);
        }
    }
    if Path::new("/.flatpak-info").exists() {
        return Some("com.saqr.rasid".to_string());
    }
    None
}

pub fn is_flatpak() -> bool {
    flatpak_id().is_some()
}

fn autostart_exe(flatpak_id: Option<&str>, exe: &str) -> String {
    match flatpak_id {
        Some(id) => format!("flatpak run --command=rasid-daemon {id}"),
        None => exe.to_string(),
    }
}

pub fn install_to(path: &Path, exe: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, desktop_content(exe))
}

pub fn uninstall_at(path: &Path) -> std::io::Result<()> {
    if path.exists() {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

pub fn install_autostart() -> std::io::Result<()> {
    let exe = autostart_exe(flatpak_id().as_deref(), &current_exe());
    install_to(&autostart_path(), &exe)
}

pub fn uninstall_autostart() -> std::io::Result<()> {
    uninstall_at(&autostart_path())
}

#[allow(dead_code)]
pub fn autostart_enabled() -> bool {
    autostart_path().exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "rasid-autostart-test-{}-{name}",
            std::process::id()
        ))
    }

    #[test]
    fn desktop_content_matches_spec_fields() {
        let out = desktop_content("/home/u/.local/bin/rasid-daemon");
        assert_eq!(
            out,
            "[Desktop Entry]\nType=Application\nName=Rasid\nExec=/home/u/.local/bin/rasid-daemon\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n"
        );
        assert!(!out.contains("OnlyShowIn"));
    }

    #[test]
    fn autostart_exe_uses_flatpak_run_inside_sandbox() {
        assert_eq!(
            autostart_exe(Some("com.saqr.rasid"), "/app/bin/rasid-daemon"),
            "flatpak run --command=rasid-daemon com.saqr.rasid"
        );
        assert_eq!(
            autostart_exe(None, "/home/u/.local/bin/rasid-daemon"),
            "/home/u/.local/bin/rasid-daemon"
        );
    }

    #[test]
    fn install_uninstall_roundtrip() {
        let dir = tmp_file("home");
        let file = dir.join(".config/autostart/rasid.desktop");
        install_to(&file, "/opt/rasid/rasid-daemon").unwrap();
        let body = std::fs::read_to_string(&file).unwrap();
        assert!(body.contains("Exec=/opt/rasid/rasid-daemon"));
        assert!(uninstall_at(&file).is_ok());
        assert!(!file.exists());
        assert!(uninstall_at(&file).is_ok()); // idempotent: missing file is not an error
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn desktop_exec_escapes_spaces_and_percent() {
        let content = desktop_content("/opt/My App/100%/rasid-daemon");
        assert!(content.contains("Exec=\"/opt/My App/100%%/rasid-daemon\""), "{content}");
        let fp = autostart_exe(Some("com.saqr.rasid"), "/ignored");
        assert!(desktop_content(&fp).contains("Exec=flatpak run --command=rasid-daemon com.saqr.rasid"));
    }
}
