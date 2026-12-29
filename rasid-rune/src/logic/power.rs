#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PowerState {
    locked: bool,
    suspended: bool,
    session_inactive: bool,
}

impl PowerState {
    pub const fn new() -> Self {
        Self {
            locked: false,
            suspended: false,
            session_inactive: false,
        }
    }

    pub fn apply(&mut self, input: PowerInput) -> Option<&'static str> {
        let was_asleep = self.locked || self.suspended || self.session_inactive;
        match input {
            PowerInput::Lock => self.locked = true,
            PowerInput::Unlock => self.locked = false,
            PowerInput::Sleep => self.suspended = true,
            PowerInput::Wake => self.suspended = false,
            PowerInput::SessionInactive => self.session_inactive = true,
            PowerInput::SessionActive => self.session_inactive = false,
        }
        let asleep = self.locked || self.suspended || self.session_inactive;
        match (was_asleep, asleep) {
            (false, true) => Some("sleep"),
            (true, false) => Some("wake"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerInput {
    Lock,
    Unlock,
    Sleep,
    Wake,
    SessionInactive,
    SessionActive,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_and_unlock_emit_one_sleep_and_wake() {
        let mut state = PowerState::new();
        assert_eq!(state.apply(PowerInput::Lock), Some("sleep"));
        assert_eq!(state.apply(PowerInput::Lock), None);
        assert_eq!(state.apply(PowerInput::Unlock), Some("wake"));
        assert_eq!(state.apply(PowerInput::Unlock), None);
    }

    #[test]
    fn lock_plus_sleep_waits_for_both_to_end() {
        let mut state = PowerState::new();
        assert_eq!(state.apply(PowerInput::Lock), Some("sleep"));
        assert_eq!(state.apply(PowerInput::Sleep), None);
        assert_eq!(state.apply(PowerInput::Unlock), None);
        assert_eq!(state.apply(PowerInput::Wake), Some("wake"));

        let mut state = PowerState::new();
        assert_eq!(state.apply(PowerInput::Lock), Some("sleep"));
        assert_eq!(state.apply(PowerInput::Sleep), None);
        assert_eq!(state.apply(PowerInput::Wake), None);
        assert_eq!(state.apply(PowerInput::Unlock), Some("wake"));
    }

    #[test]
    fn suspend_without_lock_emits_single_sleep_and_wake() {
        let mut state = PowerState::new();
        assert_eq!(state.apply(PowerInput::Sleep), Some("sleep"));
        assert_eq!(state.apply(PowerInput::Wake), Some("wake"));
        assert_eq!(state.apply(PowerInput::Wake), None);
    }

    #[test]
    fn session_inactive_acts_like_lock() {
        let mut state = PowerState::new();
        assert_eq!(state.apply(PowerInput::SessionInactive), Some("sleep"));
        assert_eq!(state.apply(PowerInput::SessionInactive), None);
        assert_eq!(state.apply(PowerInput::SessionActive), Some("wake"));
        assert_eq!(state.apply(PowerInput::SessionActive), None);
    }

    #[test]
    fn session_inactive_plus_sleep_waits_for_both() {
        let mut state = PowerState::new();
        assert_eq!(state.apply(PowerInput::SessionInactive), Some("sleep"));
        assert_eq!(state.apply(PowerInput::Sleep), None);
        assert_eq!(state.apply(PowerInput::SessionActive), None);
        assert_eq!(state.apply(PowerInput::Wake), Some("wake"));

        let mut state = PowerState::new();
        assert_eq!(state.apply(PowerInput::SessionInactive), Some("sleep"));
        assert_eq!(state.apply(PowerInput::Sleep), None);
        assert_eq!(state.apply(PowerInput::Wake), None);
        assert_eq!(state.apply(PowerInput::SessionActive), Some("wake"));
    }
}
