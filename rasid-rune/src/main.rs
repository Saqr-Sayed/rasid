fn main() {
    #[cfg(target_os = "windows")]
    if rasid_rune::updater::maybe_run_update_helper() {
        return;
    }
    rasid_rune::run_app();
}
