use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use super::{
    download_asset, replace_file_with_backup, run_checked, swap_staged_files, update_work_dir,
    validate_update_info, InstallOutcome, UpdateInfo,
};

pub(super) fn install_tar(info: &UpdateInfo) -> Result<InstallOutcome, String> {
    validate_update_info(info)?;
    let work = update_work_dir(info)?;
    let archive = download_asset(info, &work)?;
    let extracted = work.join("extract");
    extract_tar(&archive, &extracted)?;
    validate_extracted_tar(&extracted)?;

    let rune_target =
        std::env::current_exe().map_err(|e| format!("failed to locate current executable: {e}"))?;
    let parent = rune_target
        .parent()
        .ok_or("current executable has no parent directory")?;
    let daemon_target = parent.join("rasid-daemon");
    let data_dir = dirs::data_local_dir().ok_or("cannot determine user data directory")?;

    stop_linux_daemon()?;
    if let Err(err) = install_extracted_tar(&extracted, &rune_target, &daemon_target, &data_dir) {
        start_daemon_best_effort(&daemon_target);
        return Err(err);
    }
    refresh_desktop_caches(&data_dir);
    Ok(InstallOutcome::Relaunch)
}

pub(super) fn install_appimage(info: &UpdateInfo) -> Result<InstallOutcome, String> {
    validate_update_info(info)?;
    let appimage = std::env::var_os("APPIMAGE").ok_or("APPIMAGE is not set")?;
    let target = PathBuf::from(appimage);
    if !target.is_absolute() {
        return Err("APPIMAGE path must be absolute".into());
    }
    let work = update_work_dir(info)?;
    let asset = download_asset(info, &work)?;
    let parent = target
        .parent()
        .ok_or("AppImage path has no parent directory")?;
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("AppImage path has an invalid file name")?;
    let staged = parent.join(format!(".{name}.rasid-new.{}", std::process::id()));
    let _ = fs::remove_file(&staged);
    if let Err(e) = fs::copy(&asset, &staged) {
        let _ = fs::remove_file(&staged);
        return Err(format!("failed to stage AppImage update: {e}"));
    }
    if let Err(e) = fs::set_permissions(&staged, fs::Permissions::from_mode(0o755)) {
        let _ = fs::remove_file(&staged);
        return Err(format!("failed to make AppImage update executable: {e}"));
    }
    if let Err(err) = stop_linux_daemon() {
        let _ = fs::remove_file(&staged);
        return Err(err);
    }
    if let Err(err) = replace_file_with_backup(&staged, &target) {
        let _ = fs::remove_file(&staged);
        if let Some(data_dir) = dirs::data_local_dir() {
            start_daemon_best_effort(&data_dir.join("rasid/bin/rasid-daemon"));
        }
        return Err(err);
    }
    Ok(InstallOutcome::Relaunch)
}

pub(super) fn install_flatpak(info: &UpdateInfo) -> Result<InstallOutcome, String> {
    validate_update_info(info)?;
    let work = update_work_dir(info)?;
    let bundle = download_asset(info, &work)?;
    let bundle = bundle
        .to_str()
        .ok_or("update bundle path is not valid UTF-8")?;
    run_checked(
        "flatpak-spawn",
        &[
            "--host".into(),
            "flatpak".into(),
            "install".into(),
            "--user".into(),
            "--reinstall".into(),
            "--noninteractive".into(),
            "-y".into(),
            bundle.into(),
        ],
    )?;
    const RESTART_SCRIPT: &str = "pkill -f '^/app/bin/rasid-daemon' >/dev/null 2>&1 || pkill -x rasid-daemon >/dev/null 2>&1 || true\n\
if flatpak ps --columns=application >/dev/null 2>&1; then\n\
  i=0\n\
  while flatpak ps --columns=application 2>/dev/null | grep -qx 'com.saqr.rasid'; do\n\
    i=$((i+1))\n\
    [ \"$i\" -ge 40 ] && break\n\
    sleep 0.25\n\
  done\n\
  sleep 0.25\n\
else\n\
  sleep 2\n\
fi\n\
exec flatpak run com.saqr.rasid\n";
    Command::new("flatpak-spawn")
        .args(["--host", "sh", "-c", RESTART_SCRIPT])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("failed to schedule Flatpak restart: {e}"))?;
    Ok(InstallOutcome::Quit)
}

fn extract_tar(archive: &Path, destination: &Path) -> Result<(), String> {
    fs::create_dir_all(destination)
        .map_err(|e| format!("failed to create extraction directory: {e}"))?;
    let archive = archive
        .to_str()
        .ok_or("update archive path is not valid UTF-8")?;
    let destination = destination
        .to_str()
        .ok_or("update extraction path is not valid UTF-8")?;
    run_checked(
        "tar",
        &[
            "--strip-components=1".into(),
            "-xzf".into(),
            archive.into(),
            "-C".into(),
            destination.into(),
        ],
    )?;
    Ok(())
}

fn validate_extracted_tar(extracted: &Path) -> Result<(), String> {
    for name in ["rasid-rune", "rasid-daemon"] {
        let path = extracted.join(name);
        let meta = fs::metadata(&path).map_err(|_| format!("update archive is missing {name}"))?;
        if !meta.is_file() || meta.len() == 0 {
            return Err(format!("update archive has an invalid {name}"));
        }
    }
    Ok(())
}

fn stage_binary(src: &Path, target: &Path) -> Result<PathBuf, String> {
    let parent = target
        .parent()
        .ok_or_else(|| format!("binary target has no parent: {}", target.display()))?;
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("binary target has an invalid name: {}", target.display()))?;
    let staged = parent.join(format!(".{name}.rasid-new.{}", std::process::id()));
    let _ = fs::remove_file(&staged);
    if let Err(e) = fs::copy(src, &staged) {
        let _ = fs::remove_file(&staged);
        return Err(format!("failed to stage {}: {e}", target.display()));
    }
    if let Err(e) = fs::set_permissions(&staged, fs::Permissions::from_mode(0o755)) {
        let _ = fs::remove_file(&staged);
        return Err(format!(
            "failed to make staged {} executable: {e}",
            target.display()
        ));
    }
    Ok(staged)
}

fn install_extracted_tar(
    extracted: &Path,
    rune_target: &Path,
    daemon_target: &Path,
    data_dir: &Path,
) -> Result<(), String> {
    validate_extracted_tar(extracted)?;
    let staged_rune = stage_binary(&extracted.join("rasid-rune"), rune_target)?;
    let staged_daemon = match stage_binary(&extracted.join("rasid-daemon"), daemon_target) {
        Ok(staged) => staged,
        Err(err) => {
            let _ = fs::remove_file(&staged_rune);
            return Err(err);
        }
    };
    let pairs = [
        (staged_rune.clone(), rune_target.to_path_buf()),
        (staged_daemon.clone(), daemon_target.to_path_buf()),
    ];
    if let Err(err) = swap_staged_files(&pairs) {
        let _ = fs::remove_file(&staged_rune);
        let _ = fs::remove_file(&staged_daemon);
        return Err(err);
    }
    copy_metadata_best_effort(extracted, data_dir);
    Ok(())
}

fn copy_metadata_best_effort(extracted: &Path, data_dir: &Path) {
    let desktop = extracted.join("com.saqr.rasid.desktop");
    if desktop.is_file() {
        let apps = data_dir.join("applications");
        if fs::create_dir_all(&apps).is_ok() {
            let _ = fs::copy(&desktop, apps.join("com.saqr.rasid.desktop"));
        }
    }
    let icons = extracted.join("icons/hicolor");
    if icons.is_dir() {
        let _ = copy_dir_recursive(&icons, &data_dir.join("icons/hicolor"));
    }
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let target = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else if entry.file_type()?.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn refresh_desktop_caches(data_dir: &Path) {
    let _ = Command::new("gtk-update-icon-cache")
        .args(["-f", "-t"])
        .arg(data_dir.join("icons/hicolor"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = Command::new("update-desktop-database")
        .arg(data_dir.join("applications"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn stop_linux_daemon() -> Result<(), String> {
    let _ = std::process::Command::new("systemctl")
        .args(["--user", "stop", "rasid.service"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    let roots: Vec<std::path::PathBuf> = {
        let mut roots = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(parent) = exe.parent() {
                roots.push(parent.to_path_buf());
            }
        }
        if let Some(data) = dirs::data_local_dir() {
            roots.push(data.join("rasid/bin"));
        }
        roots
    };
    let ours = || -> Vec<String> {
        let Ok(output) = std::process::Command::new("pgrep")
            .args(["-x", "rasid-daemon"])
            .output()
        else {
            return Vec::new();
        };
        String::from_utf8_lossy(&output.stdout)
            .split_whitespace()
            .filter(|pid| {
                let Ok(exe) = std::fs::read_link(format!("/proc/{pid}/exe")) else {
                    return false;
                };
                let exe = exe.canonicalize().unwrap_or(exe);
                roots.iter().any(|root| {
                    let root = root.canonicalize().unwrap_or_else(|_| root.clone());
                    exe.starts_with(&root)
                })
            })
            .map(str::to_string)
            .collect()
    };
    for pid in ours() {
        let _ = std::process::Command::new("kill")
            .args(["-TERM", &pid])
            .status();
    }
    for _ in 0..40 {
        if ours().is_empty() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Err("rasid-daemon did not stop".into())
}

fn start_daemon_best_effort(daemon: &Path) {
    if daemon.is_file() {
        let _ = Command::new(daemon)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::updater::replace_file_with_backup;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_dir(name: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "rasid-updater-linux-{}-{name}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_file(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, content).unwrap();
    }

    fn no_backup_files(dir: &Path) -> bool {
        fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .all(|name| !name.contains("rasid-old"))
    }

    #[test]
    fn extract_tar_strips_top_level_directory() {
        let root = temp_dir("extract");
        let top = root.join("src/top");
        write_file(&top.join("rasid-rune"), "rune");
        write_file(&top.join("rasid-daemon"), "daemon");
        let archive = root.join("update.tar.gz");
        let status = Command::new("tar")
            .args([
                "-czf",
                archive.to_str().unwrap(),
                "-C",
                root.join("src").to_str().unwrap(),
                "top",
            ])
            .status()
            .unwrap();
        assert!(status.success());
        let dest = root.join("dest");
        extract_tar(&archive, &dest).unwrap();
        assert!(dest.join("rasid-rune").is_file());
        assert!(dest.join("rasid-daemon").is_file());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn install_extracted_tar_replaces_binaries_and_metadata() {
        let root = temp_dir("install");
        let extracted = root.join("extracted");
        write_file(&extracted.join("rasid-rune"), "new-rune");
        write_file(&extracted.join("rasid-daemon"), "new-daemon");
        write_file(
            &extracted.join("com.saqr.rasid.desktop"),
            "[Desktop Entry]\nName=Rasid\n",
        );
        write_file(
            &extracted.join("icons/hicolor/128x128/apps/com.saqr.rasid.png"),
            "icon",
        );
        let bin = root.join("bin");
        let rune_target = bin.join("rasid-rune");
        let daemon_target = bin.join("rasid-daemon");
        write_file(&rune_target, "old-rune");
        write_file(&daemon_target, "old-daemon");
        let data_dir = root.join("data");

        install_extracted_tar(&extracted, &rune_target, &daemon_target, &data_dir).unwrap();

        assert_eq!(fs::read_to_string(&rune_target).unwrap(), "new-rune");
        assert_eq!(fs::read_to_string(&daemon_target).unwrap(), "new-daemon");
        assert_ne!(
            fs::metadata(&rune_target).unwrap().permissions().mode() & 0o111,
            0
        );
        assert_ne!(
            fs::metadata(&daemon_target).unwrap().permissions().mode() & 0o111,
            0
        );
        assert_eq!(
            fs::read_to_string(data_dir.join("applications/com.saqr.rasid.desktop")).unwrap(),
            "[Desktop Entry]\nName=Rasid\n"
        );
        assert_eq!(
            fs::read_to_string(data_dir.join("icons/hicolor/128x128/apps/com.saqr.rasid.png"))
                .unwrap(),
            "icon"
        );
        assert!(no_backup_files(&bin));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn stage_tar_update_rejects_missing_binary() {
        let root = temp_dir("missing");
        let extracted = root.join("extracted");
        write_file(&extracted.join("rasid-rune"), "new-rune");
        let bin = root.join("bin");
        let rune_target = bin.join("rasid-rune");
        let daemon_target = bin.join("rasid-daemon");
        write_file(&rune_target, "old-rune");
        write_file(&daemon_target, "old-daemon");
        let data_dir = root.join("data");

        assert!(
            install_extracted_tar(&extracted, &rune_target, &daemon_target, &data_dir).is_err()
        );
        assert_eq!(fs::read_to_string(&rune_target).unwrap(), "old-rune");
        assert_eq!(fs::read_to_string(&daemon_target).unwrap(), "old-daemon");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn replace_file_with_backup_restores_old_on_failure() {
        let root = temp_dir("replace");
        let target = root.join("target");
        fs::write(&target, "old").unwrap();
        let missing = root.join("missing");
        assert!(replace_file_with_backup(&missing, &target).is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "old");
        assert!(no_backup_files(&root));

        let staged = root.join("staged");
        fs::write(&staged, "new").unwrap();
        replace_file_with_backup(&staged, &target).unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "new");
        assert!(no_backup_files(&root));
        let _ = fs::remove_dir_all(&root);
    }
}
