//! Duration formatting and ongoing-event resolution,
//! ported verbatim from `rasid-ui/src/lib/dbus.ts`
//! (`formatDuration`, `eventDuration`).
//!
//! Note: the TS `formatDuration` has an Arabic branch driven by the UI locale.
//! The GTK port always formats Latin digits here; Arabic-unit rendering belongs
//! to the UI layer (gettext), keeping this module locale-free and testable.

/// Format a duration in seconds: `None`/non-positive → "—",
/// `< 1h` → "Mm Ss", otherwise → "Hh Mm".
pub fn format_duration(secs: Option<i64>) -> String {
    let secs = match secs {
        Some(s) if s > 0 => s,
        _ => return "—".to_string(),
    };
    let m = secs / 60;
    let s = secs % 60;
    if m >= 60 {
        format!("{}h {}m", m / 60, m % 60)
    } else {
        format!("{m}m {s}s")
    }
}

/// Localized duration with Arabic-Indic digits and compact Arabic units.
pub fn format_duration_lang(lang: crate::i18n::Lang, secs: Option<i64>) -> String {
    let secs = match secs {
        Some(s) if s > 0 => s,
        _ => return "—".to_string(),
    };
    let m = secs / 60;
    let s = secs % 60;
    match lang {
        crate::i18n::Lang::En => format_duration(Some(secs)),
        crate::i18n::Lang::Ar => {
            let num = crate::i18n::num;
            if m >= 60 {
                format!("{}س {}د", num(lang, m / 60), num(lang, m % 60))
            } else {
                format!("{}د {}ث", num(lang, m), num(lang, s))
            }
        }
    }
}

/// Effective event length: stored duration, or `now - start` for the ongoing event.
/// Never negative.
pub fn event_duration(start_time: i64, duration: Option<i64>, now_sec: i64) -> i64 {
    match duration {
        Some(d) => d,
        None => (now_sec - start_time).max(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_none_and_zero_is_dash() {
        assert_eq!(format_duration(None), "—");
        assert_eq!(format_duration(Some(0)), "—");
    }

    #[test]
    fn format_minutes_seconds() {
        assert_eq!(format_duration(Some(90)), "1m 30s");
    }

    #[test]
    fn format_hours() {
        assert_eq!(format_duration(Some(3720)), "1h 2m");
        assert_eq!(format_duration(Some(3600)), "1h 0m");
    }

    #[test]
    fn localized_durations_use_arabic_digits() {
        use crate::i18n::Lang;
        assert_eq!(format_duration_lang(Lang::En, Some(90)), "1m 30s");
        assert_eq!(format_duration_lang(Lang::En, Some(3720)), "1h 2m");
        assert_eq!(format_duration_lang(Lang::Ar, Some(90)), "١د ٣٠ث");
        assert_eq!(format_duration_lang(Lang::Ar, Some(3720)), "١س ٢د");
        assert_eq!(format_duration_lang(Lang::Ar, None), "—");
        assert_eq!(format_duration_lang(Lang::Ar, Some(0)), "—");
    }

    #[test]
    fn event_duration_uses_duration_when_present() {
        assert_eq!(event_duration(1000, Some(42), 9999), 42);
    }

    #[test]
    fn event_duration_ongoing_is_now_minus_start() {
        assert_eq!(event_duration(1000, None, 1600), 600);
    }

    #[test]
    fn event_duration_never_negative() {
        assert_eq!(event_duration(2000, None, 1000), 0);
    }
}
