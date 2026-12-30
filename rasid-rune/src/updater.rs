//! In-app update discovery, validation, and installation.
//! shortcut: updates are checked against GitHub's latest stable release and rely on HTTPS without signature verification; upgrade to signed manifests if releases become sensitive.

use serde_json::Value;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const RELEASE_API_URL: &str =
    "https://api.github.com/repos/Saqr-Sayed/rasid/releases/latest";

const RELEASE_DOWNLOAD_PREFIX: &str =
    "https://github.com/Saqr-Sayed/rasid/releases/download/";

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
    let flatpak = std::env::var_os("FLATPAK_ID").is_some()
        || std::path::Path::new("/.flatpak-info").exists();
    let appimage = std::env::var_os("APPIMAGE").is_some();
    detect_linux_kind(flatpak, appimage)
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
pub fn current_package_kind() -> PackageKind {
    PackageKind::LinuxTar
}

#[allow(dead_code)]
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

        let wrong_asset_url =
            "https://github.com/Saqr-Sayed/rasid/releases/download/v3/other.exe";
        let wrong_asset_json = release_json(tag, asset, wrong_asset_url);
        assert!(
            release_info_from_json(&wrong_asset_json, "2.0.0", PackageKind::LinuxTar, "x86_64")
                .is_err()
        );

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
}
