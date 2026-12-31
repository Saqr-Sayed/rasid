//! In-app update discovery, validation, and installation.
//! shortcut: updates are checked against GitHub's latest stable release and rely on HTTPS without signature verification; upgrade to signed manifests if releases become sensitive.

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const RELEASE_API_URL: &str = "https://api.github.com/repos/Saqr-Sayed/rasid/releases/latest";

const RELEASE_DOWNLOAD_PREFIX: &str = "https://github.com/Saqr-Sayed/rasid/releases/download/";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageKind {
    LinuxTar,
    AppImage,
    Flatpak,
    WindowsExe,
    MacBundle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub asset_name: String,
    pub download_url: String,
    pub kind: PackageKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateRequest {
    Check,
    Install(UpdateInfo),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallOutcome {
    Relaunch,
    Quit,
}

pub fn expected_asset(kind: PackageKind, tag: &str, arch: &str) -> String {
    match kind {
        PackageKind::LinuxTar => format!("rasid-{tag}-linux-{arch}.tar.gz"),
        PackageKind::AppImage => format!("rasid-{tag}-linux-{arch}.AppImage"),
        PackageKind::Flatpak => format!("rasid-{tag}-linux-{arch}.flatpak"),
        PackageKind::WindowsExe => format!("rasid-{tag}-windows-x86_64.exe"),
        PackageKind::MacBundle => format!("rasid-{tag}-macos-{arch}.zip"),
    }
}

pub fn is_newer_version(release_tag: &str, current_version: &str) -> bool {
    let Some(release) = parse_version(release_tag) else {
        return false;
    };
    let Some(current) = parse_version(current_version) else {
        return false;
    };
    let len = release.len().max(current.len());
    for i in 0..len {
        let r = release.get(i).copied().unwrap_or(0);
        let c = current.get(i).copied().unwrap_or(0);
        if r != c {
            return r > c;
        }
    }
    false
}

pub fn release_info_from_json(
    json: &str,
    current_version: &str,
    kind: PackageKind,
    arch: &str,
) -> Result<Option<UpdateInfo>, String> {
    let value: Value =
        serde_json::from_str(json).map_err(|e| format!("invalid release JSON: {e}"))?;
    let Some(tag) = value.get("tag_name").and_then(Value::as_str) else {
        return Err("release JSON missing tag_name".into());
    };
    if !valid_tag(tag) || !is_newer_version(tag, current_version) {
        return Ok(None);
    }
    let asset_name = expected_asset(kind, tag, arch);
    let Some(assets) = value.get("assets").and_then(Value::as_array) else {
        return Ok(None);
    };
    let Some(asset) = assets
        .iter()
        .find(|asset| asset.get("name").and_then(Value::as_str) == Some(asset_name.as_str()))
    else {
        return Ok(None);
    };
    let Some(url) = asset.get("browser_download_url").and_then(Value::as_str) else {
        return Err("release asset missing browser_download_url".into());
    };
    let expected_url = format!("{RELEASE_DOWNLOAD_PREFIX}{tag}/{asset_name}");
    if url != expected_url {
        return Err(format!("untrusted release asset URL: {url}"));
    }
    Ok(Some(UpdateInfo {
        version: tag.to_string(),
        asset_name,
        download_url: url.to_string(),
        kind,
    }))
}

#[cfg(target_os = "windows")]
pub fn current_package_kind() -> PackageKind {
    PackageKind::WindowsExe
}

#[cfg(target_os = "macos")]
pub fn current_package_kind() -> PackageKind {
    PackageKind::MacBundle
}

#[cfg(target_os = "linux")]
pub fn current_package_kind() -> PackageKind {
    let flatpak =
        std::env::var_os("FLATPAK_ID").is_some() || std::path::Path::new("/.flatpak-info").exists();
    let appimage = std::env::var_os("APPIMAGE").is_some();
    detect_linux_kind(flatpak, appimage)
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
pub fn current_package_kind() -> PackageKind {
    PackageKind::LinuxTar
}

pub(crate) fn current_arch() -> &'static str {
    std::env::consts::ARCH
}

fn parse_version(version: &str) -> Option<Vec<u64>> {
    let version = version
        .strip_prefix('v')
        .or_else(|| version.strip_prefix('V'))
        .unwrap_or(version);
    if version.is_empty() {
        return None;
    }
    version
        .split('.')
        .map(|part| {
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            part.parse::<u64>().ok()
        })
        .collect()
}

fn valid_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 64
        && !tag.contains("..")
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

#[cfg(any(target_os = "linux", test))]
fn detect_linux_kind(flatpak: bool, appimage: bool) -> PackageKind {
    if flatpak {
        PackageKind::Flatpak
    } else if appimage {
        PackageKind::AppImage
    } else {
        PackageKind::LinuxTar
    }
}

pub fn validate_update_info(info: &UpdateInfo) -> Result<(), String> {
    if !valid_tag(&info.version) {
        return Err(format!("invalid update tag: {}", info.version));
    }
    let expected = expected_asset(info.kind, &info.version, current_arch());
    if info.asset_name != expected {
        return Err(format!("unexpected update asset: {}", info.asset_name));
    }
    let expected_url = format!(
        "{RELEASE_DOWNLOAD_PREFIX}{}/{}",
        info.version, info.asset_name
    );
    if info.download_url != expected_url {
        return Err(format!("untrusted update URL: {}", info.download_url));
    }
    Ok(())
}

pub fn install_update(info: &UpdateInfo) -> Result<InstallOutcome, String> {
    #[cfg(target_os = "linux")]
    {
        match info.kind {
            PackageKind::LinuxTar => linux::install_tar(info),
            PackageKind::AppImage => linux::install_appimage(info),
            PackageKind::Flatpak => linux::install_flatpak(info),
            _ => Err("update package type is not supported on this platform".into()),
        }
    }
    #[cfg(target_os = "windows")]
    {
        match info.kind {
            PackageKind::WindowsExe => windows::install_exe(info),
            _ => Err("update package type is not supported on this platform".into()),
        }
    }
    #[cfg(target_os = "macos")]
    {
        match info.kind {
            PackageKind::MacBundle => macos::install_bundle(info),
            _ => Err("update package type is not supported on this platform".into()),
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        let _ = info;
        Err("update installation is not supported on this platform yet".into())
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn parse_update_helper_args(args: &[String]) -> Option<(PathBuf, u32)> {
    if args.len() != 3 || args[0] != "--apply-update" || args[1].is_empty() {
        return None;
    }
    let pid = args[2].parse::<u32>().ok()?;
    Some((PathBuf::from(&args[1]), pid))
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn app_bundle_path(exe: &Path) -> Option<PathBuf> {
    exe.ancestors()
        .find(|path| path.extension().and_then(|ext| ext.to_str()) == Some("app"))
        .map(Path::to_path_buf)
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn find_extracted_app(dir: &Path) -> Result<PathBuf, String> {
    let entries = fs::read_dir(dir)
        .map_err(|e| format!("failed to read extracted update {}: {e}", dir.display()))?;
    let mut apps = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("failed to inspect extracted update: {e}"))?;
        let path = entry.path();
        if path.is_dir() && path.extension().and_then(|ext| ext.to_str()) == Some("app") {
            apps.push(path);
        }
    }
    if apps.len() == 1 {
        Ok(apps.remove(0))
    } else {
        Err(format!(
            "expected one app bundle in update, found {}",
            apps.len()
        ))
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn remove_path(path: &Path) -> std::io::Result<()> {
    if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) fn replace_bundle_with_backup(
    new_bundle: &Path,
    current_bundle: &Path,
) -> Result<(), String> {
    let backup = backup_path(current_bundle)?;
    if backup.exists() {
        let _ = remove_path(&backup);
    }
    let had_existing = current_bundle.exists();
    if had_existing {
        fs::rename(current_bundle, &backup).map_err(|e| {
            format!(
                "failed to back up app bundle {} to {}: {e}",
                current_bundle.display(),
                backup.display()
            )
        })?;
    }
    if let Err(e) = fs::rename(new_bundle, current_bundle) {
        if had_existing {
            let _ = fs::rename(&backup, current_bundle);
        }
        return Err(format!(
            "failed to replace app bundle {} with {}: {e}",
            current_bundle.display(),
            new_bundle.display()
        ));
    }
    if had_existing {
        let _ = remove_path(&backup);
    }
    Ok(())
}

#[cfg(target_os = "windows")]
pub fn maybe_run_update_helper() -> bool {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse_update_helper_args(&args) {
        Some((path, pid)) => windows::apply_update(&path, pid),
        None => false,
    }
}

pub fn check_for_update() -> Result<Option<UpdateInfo>, String> {
    if std::env::var_os("FLATPAK_ID").is_some() || std::path::Path::new("/.flatpak-info").exists() {
        return Err("Flatpak updates are managed by your software center".into());
    }
    let args = vec![
        "-fsSL".into(),
        "--connect-timeout".into(),
        "10".into(),
        "--max-time".into(),
        "30".into(),
        "-H".into(),
        "User-Agent: rasid-updater".into(),
        "-H".into(),
        "Accept: application/vnd.github+json".into(),
        RELEASE_API_URL.into(),
    ];
    let stdout = run_checked("curl", &args)?;
    release_info_from_json(
        &stdout,
        CURRENT_VERSION,
        current_package_kind(),
        current_arch(),
    )
}

fn error_marker_dir() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("rasid")
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn write_update_error_marker_at(dir: &Path, message: &str) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| {
        format!(
            "failed to create update marker directory {}: {e}",
            dir.display()
        )
    })?;
    fs::write(dir.join("update-error.txt"), message)
        .map_err(|e| format!("failed to write update error marker: {e}"))
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn take_update_error_from(dir: &Path) -> Option<String> {
    let path = dir.join("update-error.txt");
    let message = fs::read_to_string(&path).ok()?;
    let _ = fs::remove_file(&path);
    let message = message.trim().to_string();
    if message.is_empty() {
        None
    } else {
        Some(message)
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn write_update_error_marker(message: &str) {
    let _ = write_update_error_marker_at(&error_marker_dir(), message);
}

pub fn take_update_error() -> Option<String> {
    take_update_error_from(&error_marker_dir())
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(super) fn ensure_parent_writable(target: &Path) -> Result<(), String> {
    let parent = target
        .parent()
        .ok_or_else(|| format!("update target has no parent: {}", target.display()))?;
    if !parent.is_dir() {
        return Err(format!("update directory is missing: {}", parent.display()));
    }
    let probe = parent.join(format!(".rasid-write-test.{}", std::process::id()));
    match fs::write(&probe, b"") {
        Ok(()) => {
            let _ = fs::remove_file(&probe);
            Ok(())
        }
        Err(e) => Err(format!(
            "update directory is not writable {}: {e}",
            parent.display()
        )),
    }
}

pub fn spawn(handle: rune::AppHandle<crate::State>, rx: std::sync::mpsc::Receiver<UpdateRequest>) {
    let result = std::thread::Builder::new()
        .name("rasid-updater".into())
        .spawn(move || updater_loop(handle, rx));
    if let Err(err) = result {
        eprintln!("rasid: failed to start updater: {err}");
    }
}

/// No network until the user asks: the thread waits for `Check` or `Install`.
fn updater_loop(
    handle: rune::AppHandle<crate::State>,
    rx: std::sync::mpsc::Receiver<UpdateRequest>,
) {
    while let Ok(request) = rx.recv() {
        match request {
            UpdateRequest::Check => {
                let result = check_for_update();
                handle.update_if(move |s, tx| {
                    s.update_checking = false;
                    match result {
                        Ok(update) => {
                            s.update_up_to_date = update.is_none();
                            s.update_error = None;
                            if !s.updating {
                                s.update = update;
                            }
                        }
                        Err(err) => {
                            s.update_up_to_date = false;
                            s.update_error = Some(err);
                        }
                    }
                    tx.instant();
                    true
                });
            }
            UpdateRequest::Install(info) => match install_update(&info) {
                Ok(InstallOutcome::Relaunch) => {
                    handle.relaunch();
                    return;
                }
                Ok(InstallOutcome::Quit) => {
                    handle.quit();
                    return;
                }
                Err(err) => {
                    handle.update_if(move |s, tx| {
                        s.updating = false;
                        s.update_error = Some(err);
                        tx.instant();
                        true
                    });
                }
            },
        }
    }
}

pub(super) fn run_checked(program: &str, args: &[String]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("failed to run {program}: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        return Err(if detail.is_empty() {
            format!("{program} exited with {}", output.status)
        } else {
            format!("{program} failed: {detail}")
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub(super) fn update_work_dir(info: &UpdateInfo) -> Result<PathBuf, String> {
    validate_update_info(info)?;
    let base = dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("rasid")
        .join("updates");
    let dir = base.join(&info.version);
    if dir.exists() {
        fs::remove_dir_all(&dir)
            .map_err(|e| format!("failed to clear update cache {}: {e}", dir.display()))?;
    }
    fs::create_dir_all(&dir)
        .map_err(|e| format!("failed to create update cache {}: {e}", dir.display()))?;
    Ok(dir)
}

pub(super) fn download_asset(info: &UpdateInfo, dir: &Path) -> Result<PathBuf, String> {
    validate_update_info(info)?;
    fs::create_dir_all(dir)
        .map_err(|e| format!("failed to create update directory {}: {e}", dir.display()))?;
    let target = dir.join(&info.asset_name);
    let target_str = target
        .to_str()
        .ok_or("update destination path is not valid UTF-8")?;
    let args = vec![
        "-fsSL".into(),
        "--retry".into(),
        "2".into(),
        "--connect-timeout".into(),
        "15".into(),
        "--max-time".into(),
        "600".into(),
        "-o".into(),
        target_str.into(),
        info.download_url.clone(),
    ];
    run_checked("curl", &args)?;
    let meta = fs::metadata(&target)
        .map_err(|e| format!("failed to read downloaded update {}: {e}", target.display()))?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(format!("downloaded update is empty: {}", target.display()));
    }
    Ok(target)
}

fn backup_path(target: &Path) -> Result<PathBuf, String> {
    let parent = target
        .parent()
        .ok_or_else(|| format!("update target has no parent: {}", target.display()))?;
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("update target has invalid name: {}", target.display()))?;
    Ok(parent.join(format!(".{name}.rasid-old.{}", std::process::id())))
}

pub(super) fn replace_file_with_backup(staged: &Path, target: &Path) -> Result<(), String> {
    let backup = backup_path(target)?;
    let _ = fs::remove_file(&backup);
    let had_existing = target.exists();
    if had_existing {
        fs::rename(target, &backup).map_err(|e| {
            format!(
                "failed to back up {} to {}: {e}",
                target.display(),
                backup.display()
            )
        })?;
    }
    if let Err(e) = fs::rename(staged, target) {
        if had_existing {
            let _ = fs::rename(&backup, target);
        }
        return Err(format!(
            "failed to replace {} with {}: {e}",
            target.display(),
            staged.display()
        ));
    }
    if had_existing {
        let _ = fs::remove_file(&backup);
    }
    Ok(())
}

pub(super) fn swap_staged_files(pairs: &[(PathBuf, PathBuf)]) -> Result<(), String> {
    let mut swapped: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    for (staged, target) in pairs {
        let backup = backup_path(target)?;
        let _ = fs::remove_file(&backup);
        let had_existing = target.exists();
        if had_existing {
            if let Err(e) = fs::rename(target, &backup) {
                for (done_target, done_backup) in swapped.iter().rev() {
                    let _ = fs::remove_file(done_target);
                    if let Some(done_backup) = done_backup {
                        let _ = fs::rename(done_backup, done_target);
                    }
                }
                return Err(format!(
                    "failed to back up {} to {}: {e}",
                    target.display(),
                    backup.display()
                ));
            }
        }
        if let Err(e) = fs::rename(staged, target) {
            if had_existing {
                let _ = fs::rename(&backup, target);
            }
            for (done_target, done_backup) in swapped.iter().rev() {
                let _ = fs::remove_file(done_target);
                if let Some(done_backup) = done_backup {
                    let _ = fs::rename(done_backup, done_target);
                }
            }
            return Err(format!(
                "failed to replace {} with {}: {e}",
                target.display(),
                staged.display()
            ));
        }
        swapped.push((target.clone(), had_existing.then_some(backup)));
    }
    for (_, backup) in swapped {
        if let Some(backup) = backup {
            let _ = fs::remove_file(backup);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release_json(tag: &str, asset: &str, url: &str) -> String {
        serde_json::json!({
            "tag_name": tag,
            "assets": [{
                "name": asset,
                "browser_download_url": url,
            }],
        })
        .to_string()
    }

    #[test]
    fn version_compare_normalizes_tags_and_padding() {
        assert_eq!(parse_version("v2"), Some(vec![2]));
        assert_eq!(parse_version("V2.0"), Some(vec![2, 0]));
        assert!(!is_newer_version("v2", "2.0.0"));
        assert!(!is_newer_version("v2.0.0", "2.0.0"));
        assert!(is_newer_version("v2.0.1", "2.0.0"));
        assert!(is_newer_version("v2.1", "2.0.0"));
        assert!(is_newer_version("v3", "2.0.0"));
        assert!(is_newer_version("v10", "v9"));
        assert!(!is_newer_version("2.0.0-beta", "2.0.0"));
        assert!(!is_newer_version("latest", "2.0.0"));
        assert!(!is_newer_version("", "2.0.0"));
        assert!(!is_newer_version("v3..1", "2.0.0"));
    }

    #[test]
    fn expected_assets_cover_platforms() {
        assert_eq!(
            expected_asset(PackageKind::LinuxTar, "v3", "x86_64"),
            "rasid-v3-linux-x86_64.tar.gz"
        );
        assert_eq!(
            expected_asset(PackageKind::AppImage, "v3", "x86_64"),
            "rasid-v3-linux-x86_64.AppImage"
        );
        assert_eq!(
            expected_asset(PackageKind::Flatpak, "v3", "x86_64"),
            "rasid-v3-linux-x86_64.flatpak"
        );
        assert_eq!(
            expected_asset(PackageKind::WindowsExe, "v3", "aarch64"),
            "rasid-v3-windows-x86_64.exe"
        );
        assert_eq!(
            expected_asset(PackageKind::MacBundle, "v3", "aarch64"),
            "rasid-v3-macos-aarch64.zip"
        );
    }

    #[test]
    fn release_selection_requires_expected_asset_and_url() {
        let tag = "v3";
        let asset = "rasid-v3-linux-x86_64.tar.gz";
        let url =
            "https://github.com/Saqr-Sayed/rasid/releases/download/v3/rasid-v3-linux-x86_64.tar.gz";
        let json = release_json(tag, asset, url);
        let info = release_info_from_json(&json, "2.0.0", PackageKind::LinuxTar, "x86_64")
            .unwrap()
            .expect("expected update");
        assert_eq!(
            info,
            UpdateInfo {
                version: "v3".into(),
                asset_name: asset.into(),
                download_url: url.into(),
                kind: PackageKind::LinuxTar,
            }
        );

        let json_v2 = release_json(
            "v2",
            "rasid-v2-linux-x86_64.tar.gz",
            "https://github.com/Saqr-Sayed/rasid/releases/download/v2/rasid-v2-linux-x86_64.tar.gz",
        );
        assert_eq!(
            release_info_from_json(&json_v2, "2.0.0", PackageKind::LinuxTar, "x86_64"),
            Ok(None)
        );

        let missing_asset = release_json(tag, "other.zip", url);
        assert_eq!(
            release_info_from_json(&missing_asset, "2.0.0", PackageKind::LinuxTar, "x86_64"),
            Ok(None)
        );

        let http_url = url.replace("https://", "http://");
        let http_json = release_json(tag, asset, &http_url);
        assert!(
            release_info_from_json(&http_json, "2.0.0", PackageKind::LinuxTar, "x86_64").is_err()
        );

        let wrong_repo = url.replace("Saqr-Sayed", "someone-else");
        let wrong_repo_json = release_json(tag, asset, &wrong_repo);
        assert!(
            release_info_from_json(&wrong_repo_json, "2.0.0", PackageKind::LinuxTar, "x86_64")
                .is_err()
        );

        let wrong_asset_url = "https://github.com/Saqr-Sayed/rasid/releases/download/v3/other.exe";
        let wrong_asset_json = release_json(tag, asset, wrong_asset_url);
        assert!(release_info_from_json(
            &wrong_asset_json,
            "2.0.0",
            PackageKind::LinuxTar,
            "x86_64"
        )
        .is_err());

        let traversal = release_json(
            "v3/evil",
            "rasid-v3/evil-linux-x86_64.tar.gz",
            "https://github.com/Saqr-Sayed/rasid/releases/download/v3/evil",
        );
        assert_eq!(
            release_info_from_json(&traversal, "2.0.0", PackageKind::LinuxTar, "x86_64"),
            Ok(None)
        );

        let double_dot = release_json(
            "v3..1",
            "rasid-v3..1-linux-x86_64.tar.gz",
            "https://github.com/Saqr-Sayed/rasid/releases/download/v3..1/rasid-v3..1-linux-x86_64.tar.gz",
        );
        assert_eq!(
            release_info_from_json(&double_dot, "2.0.0", PackageKind::LinuxTar, "x86_64"),
            Ok(None)
        );

        assert!(release_info_from_json("{", "2.0.0", PackageKind::LinuxTar, "x86_64").is_err());
    }

    #[test]
    fn linux_kind_detection_prefers_flatpak() {
        assert_eq!(detect_linux_kind(true, true), PackageKind::Flatpak);
        assert_eq!(detect_linux_kind(false, true), PackageKind::AppImage);
        assert_eq!(detect_linux_kind(false, false), PackageKind::LinuxTar);
    }

    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(name: &str) -> PathBuf {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "rasid-updater-test-{}-{name}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn tar_info(version: &str) -> UpdateInfo {
        let asset = format!("rasid-{version}-linux-x86_64.tar.gz");
        UpdateInfo {
            version: version.into(),
            asset_name: asset.clone(),
            download_url: format!(
                "https://github.com/Saqr-Sayed/rasid/releases/download/{version}/{asset}"
            ),
            kind: PackageKind::LinuxTar,
        }
    }

    fn no_backup_files(dir: &std::path::Path) -> bool {
        fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .all(|name| !name.contains("rasid-old"))
    }

    #[test]
    fn validate_update_info_rejects_wrong_url_and_asset() {
        assert!(validate_update_info(&tar_info("v3")).is_ok());

        let http = UpdateInfo {
            download_url: tar_info("v3").download_url.replace("https://", "http://"),
            ..tar_info("v3")
        };
        assert!(validate_update_info(&http).is_err());

        let wrong_asset = UpdateInfo {
            asset_name: "rasid-v3-linux-x86_64.zip".into(),
            ..tar_info("v3")
        };
        assert!(validate_update_info(&wrong_asset).is_err());

        let wrong_tag = tar_info("v3/../evil");
        assert!(validate_update_info(&wrong_tag).is_err());
    }

    #[test]
    fn swap_staged_files_restores_previous_targets() {
        let dir = temp_dir("swap-rollback");
        let target = dir.join("rune");
        let staged = dir.join("staged-rune");
        fs::write(&target, "old").unwrap();
        fs::write(&staged, "new").unwrap();
        let blocker = dir.join("blocker");
        fs::write(&blocker, "not a directory").unwrap();
        let staged_daemon = dir.join("staged-daemon");
        fs::write(&staged_daemon, "new-daemon").unwrap();
        let failed_target = blocker.join("daemon");
        let pairs = vec![
            (staged.clone(), target.clone()),
            (staged_daemon, failed_target),
        ];
        assert!(swap_staged_files(&pairs).is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "old");
        assert!(no_backup_files(&dir));
        let _ = fs::remove_dir_all(&dir);

        let dir = temp_dir("swap-success");
        let target_a = dir.join("rune");
        let target_b = dir.join("daemon");
        let staged_a = dir.join("staged-rune");
        let staged_b = dir.join("staged-daemon");
        fs::write(&target_a, "old-rune").unwrap();
        fs::write(&target_b, "old-daemon").unwrap();
        fs::write(&staged_a, "new-rune").unwrap();
        fs::write(&staged_b, "new-daemon").unwrap();
        swap_staged_files(&[(staged_a, target_a.clone()), (staged_b, target_b.clone())]).unwrap();
        assert_eq!(fs::read_to_string(&target_a).unwrap(), "new-rune");
        assert_eq!(fs::read_to_string(&target_b).unwrap(), "new-daemon");
        assert!(no_backup_files(&dir));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_and_work_dir_reject_bad_asset() {
        let info = tar_info("v999.2.2");
        let dir = update_work_dir(&info).unwrap();
        assert!(dir.ends_with("v999.2.2"));
        let stale = dir.join("stale");
        fs::write(&stale, "stale").unwrap();
        let dir = update_work_dir(&info).unwrap();
        assert!(!stale.exists());

        let bad_url = UpdateInfo {
            download_url: "http://127.0.0.1:9/update.tar.gz".into(),
            ..info.clone()
        };
        assert!(download_asset(&bad_url, &dir).is_err());
        let bad_asset = UpdateInfo {
            asset_name: "other.tar.gz".into(),
            ..info.clone()
        };
        assert!(download_asset(&bad_asset, &dir).is_err());
        assert!(!dir.join(&bad_url.asset_name).exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_helper_args_requires_exact_three_args() {
        let args = vec![
            "--apply-update".to_string(),
            r"C:\Rasid\rasid-rune.exe".to_string(),
            "1234".to_string(),
        ];
        assert_eq!(
            parse_update_helper_args(&args),
            Some((PathBuf::from(r"C:\Rasid\rasid-rune.exe"), 1234))
        );
        assert!(parse_update_helper_args(&[]).is_none());
        assert!(parse_update_helper_args(&args[..2]).is_none());
        let mut extra = args.clone();
        extra.push("extra".into());
        assert!(parse_update_helper_args(&extra).is_none());
        let mut bad_pid = args.clone();
        bad_pid[2] = "nope".into();
        assert!(parse_update_helper_args(&bad_pid).is_none());
        let mut bad_flag = args.clone();
        bad_flag[0] = "--other".into();
        assert!(parse_update_helper_args(&bad_flag).is_none());
    }

    #[test]
    fn app_bundle_path_finds_outer_app() {
        assert_eq!(
            app_bundle_path(Path::new(
                "/Applications/راصد.app/Contents/MacOS/rasid-rune"
            )),
            Some(PathBuf::from("/Applications/راصد.app"))
        );
        assert_eq!(
            app_bundle_path(Path::new("/usr/local/bin/rasid-rune")),
            None
        );
    }

    #[test]
    fn find_extracted_app_requires_single_app() {
        let root = temp_dir("find-app");
        let good = root.join("good");
        fs::create_dir_all(good.join("راصد.app/Contents/MacOS")).unwrap();
        fs::write(good.join("راصد.app/Contents/MacOS/rasid-rune"), "bin").unwrap();
        assert_eq!(find_extracted_app(&good).unwrap(), good.join("راصد.app"));

        let empty = root.join("empty");
        fs::create_dir_all(&empty).unwrap();
        assert!(find_extracted_app(&empty).is_err());

        let two = root.join("two");
        fs::create_dir_all(two.join("A.app")).unwrap();
        fs::create_dir_all(two.join("B.app")).unwrap();
        assert!(find_extracted_app(&two).is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn replace_bundle_restores_current_bundle_when_move_fails() {
        let root = temp_dir("replace-bundle");
        let current = root.join("راصد.app");
        fs::create_dir_all(&current).unwrap();
        fs::write(current.join("old.txt"), "old").unwrap();
        let missing_new = root.join("missing.app");
        assert!(replace_bundle_with_backup(&missing_new, &current).is_err());
        assert_eq!(fs::read_to_string(current.join("old.txt")).unwrap(), "old");
        assert!(no_backup_files(&root));

        let new_bundle = root.join("new.app");
        fs::create_dir_all(&new_bundle).unwrap();
        fs::write(new_bundle.join("new.txt"), "new").unwrap();
        replace_bundle_with_backup(&new_bundle, &current).unwrap();
        assert_eq!(fs::read_to_string(current.join("new.txt")).unwrap(), "new");
        assert!(!current.join("old.txt").exists());
        assert!(no_backup_files(&root));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn update_error_marker_is_read_and_cleared() {
        let dir = temp_dir("marker");
        write_update_error_marker_at(&dir, "copy failed").unwrap();
        assert_eq!(take_update_error_from(&dir).as_deref(), Some("copy failed"));
        assert_eq!(take_update_error_from(&dir), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ensure_parent_writable_accepts_directory_and_rejects_missing_parent() {
        let dir = temp_dir("writable");
        let target = dir.join("rasid-rune.exe");
        assert!(ensure_parent_writable(&target).is_ok());
        assert!(fs::read_dir(&dir).unwrap().next().is_none());
        let missing = dir.join("missing").join("rasid-rune.exe");
        assert!(ensure_parent_writable(&missing).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
