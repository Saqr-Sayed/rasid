use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use super::{
    download_asset, ensure_parent_writable, update_work_dir, validate_update_info,
    write_update_error_marker, InstallOutcome, UpdateInfo,
};

pub(super) fn install_exe(info: &UpdateInfo) -> Result<InstallOutcome, String> {
    validate_update_info(info)?;
    let dir = update_work_dir(info)?;
    let new_exe = download_asset(info, &dir)?;
    let old_exe =
        std::env::current_exe().map_err(|e| format!("failed to locate current executable: {e}"))?;
    ensure_parent_writable(&old_exe)?;
    let mut command = Command::new(&new_exe);
    command
        .arg("--apply-update")
        .arg(&old_exe)
        .arg(std::process::id().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    use std::os::windows::process::CommandExt;
    command.creation_flags(0x0800_0000);
    command
        .spawn()
        .map_err(|e| format!("failed to start update helper {}: {e}", new_exe.display()))?;
    Ok(InstallOutcome::Quit)
}

pub(super) fn apply_update(old_exe: &Path, pid: u32) -> bool {
    wait_for_pid(pid);
    let current_exe = match std::env::current_exe() {
        Ok(path) => path,
        Err(e) => fail_update(old_exe, format!("failed to locate helper executable: {e}")),
    };
    if let Err(e) = fs::copy(&current_exe, old_exe) {
        fail_update(
            old_exe,
            format!("failed to replace {}: {e}", old_exe.display()),
        );
    }
    if let Err(e) = spawn_restarted(old_exe) {
        fail_update(
            old_exe,
            format!("failed to start {}: {e}", old_exe.display()),
        );
    }
    true
}

fn fail_update(old_exe: &Path, message: String) -> ! {
    eprintln!("rasid updater: {message}");
    write_update_error_marker(&message);
    let _ = spawn_restarted(old_exe);
    std::process::exit(1);
}

fn wait_for_pid(pid: u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, INFINITE, PROCESS_SYNCHRONIZE,
    };
    unsafe {
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !handle.is_null() {
            WaitForSingleObject(handle, INFINITE);
            CloseHandle(handle);
        }
    }
}

fn spawn_restarted(exe: &Path) -> std::io::Result<()> {
    Command::new(exe)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
}
