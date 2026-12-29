use rune::LoginItemStatus;

pub fn login_item_supported(status: LoginItemStatus, is_macos: bool) -> bool {
    if is_macos && matches!(status, LoginItemStatus::NotFound) {
        false
    } else {
        status.is_supported()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn not_found_is_unsupported_only_on_macos() {
        assert!(!login_item_supported(LoginItemStatus::NotFound, true));
        assert_eq!(
            login_item_supported(LoginItemStatus::NotFound, false),
            LoginItemStatus::NotFound.is_supported()
        );
    }

    #[test]
    fn other_statuses_follow_rune() {
        for status in [
            LoginItemStatus::Enabled,
            LoginItemStatus::Disabled,
            LoginItemStatus::RequiresApproval,
            LoginItemStatus::Unsupported,
        ] {
            assert_eq!(login_item_supported(status, true), status.is_supported());
            assert_eq!(login_item_supported(status, false), status.is_supported());
        }
    }
}
