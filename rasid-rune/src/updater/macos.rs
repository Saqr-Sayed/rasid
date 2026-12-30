use std::fs;

use super::{
    app_bundle_path, download_asset, find_extracted_app, replace_bundle_with_backup, run_checked,
    update_work_dir, validate_update_info, InstallOutcome, UpdateInfo,
};

pub(super) fn install_bundle(info: &UpdateInfo) -> Result<InstallOutcome, String> {
    validate_update_info(info)?;
    let dir = update_work_dir(info)?;
    let zip = download_asset(info, &dir)?;
    let extract = dir.join("extract");
    fs::create_dir_all(&extract).map_err(|e| {
        format!(
            "failed to create extract directory {}: {e}",
            extract.display()
        )
    })?;
    let args = vec![
        "-x".into(),
        "-k".into(),
        zip.to_string_lossy().into_owned(),
        extract.to_string_lossy().into_owned(),
    ];
    run_checked("/usr/bin/ditto", &args)?;
    let new_app = find_extracted_app(&extract)?;
    let rune_bin = new_app.join("Contents/MacOS/rasid-rune");
    if !rune_bin.is_file() {
        return Err(format!(
            "downloaded app bundle is missing {}",
            rune_bin.display()
        ));
    }
    let exe =
        std::env::current_exe().map_err(|e| format!("failed to locate current executable: {e}"))?;
    let current_bundle = app_bundle_path(&exe)
        .ok_or_else(|| "Rasid is not running from a macOS app bundle".to_string())?;
    let parent = current_bundle
        .parent()
        .ok_or_else(|| "app bundle has no parent directory".to_string())?;
    let meta =
        fs::metadata(parent).map_err(|e| format!("failed to inspect {}: {e}", parent.display()))?;
    if !meta.is_dir() || meta.permissions().readonly() {
        return Err(format!(
            "update directory is not writable: {}",
            parent.display()
        ));
    }
    replace_bundle_with_backup(&new_app, &current_bundle)?;
    Ok(InstallOutcome::Relaunch)
}
