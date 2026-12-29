//! Duration formatting and ongoing-event resolution,
//! ported verbatim from `rasid-ui/src/lib/dbus.ts`
//! (`formatDuration`, `eventDuration`).
//!
//! Note: the TS `formatDuration` has an Arabic branch driven by the UI locale.
//! The GTK port always formats Latin digits here; Arabic-unit rendering belongs
//! to the UI layer (gettext), keeping this module locale-free and testable.

/// Format a duration in seconds: `None`/non-positive → "—",
/// `< 1h` → "Mm" or "Mm Ss", otherwise → "Hh" or "Hh Mm".
pub fn format_duration(secs: Option<i64>) -> String {
    let secs = match secs {
        Some(s) if s > 0 => s,
        _ => return "—".to_string(),
    };
    let m = secs / 60;
    let s = secs % 60;
    if m >= 60 {
        let (h, rem) = (m / 60, m % 60);
        if rem > 0 { format!("{h}h {rem}m") } else { format!("{h}h") }
    } else if m == 0 {
        format!("{s}s")
    } else if s > 0 {
        format!("{m}m {s}s")
    } else {
        format!("{m}m")
    }
}

/// Localized compact duration with Western digits and Arabic units.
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
                let (h, rem) = (m / 60, m % 60);
                if rem > 0 {
                    format!("{}س {}د", num(lang, h), num(lang, rem))
                } else {
                    format!("{}س", num(lang, h))
                }
            } else if m == 0 {
                format!("{}ث", num(lang, s))
            } else if s > 0 {
                format!("{}د {}ث", num(lang, m), num(lang, s))
            } else {
                format!("{}د", num(lang, m))
            }
        }
    }
}

/// Effective event length: stored duration, or `now - start` for the ongoing event.
/// Never negative.
pub fn event_duration(start_time: i64, duration: Option<i64>, now_sec: i64) -> i64 {
    match duration {
        Some(d) => d.max(0),
        None => (now_sec - start_time).max(0),
    }
}

/// Seconds of `[start_time, start_time + duration)` (open → ends at now) that
/// fall inside the inclusive range `[from, to]`.
pub fn event_overlap(
    start_time: i64,
    duration: Option<i64>,
    now_sec: i64,
    from: i64,
    to: i64,
) -> i64 {
    let end = start_time.saturating_add(event_duration(start_time, duration, now_sec));
    let s = start_time.max(from);
    let e = end.min(to.saturating_add(1));
    (e - s).max(0)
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
    fn format_compact_durations() {
        assert_eq!(format_duration(Some(30)), "30s");
        assert_eq!(format_duration(Some(60)), "1m");
        assert_eq!(format_duration(Some(3720)), "1h 2m");
        assert_eq!(format_duration(Some(3600)), "1h");
        assert_eq!(format_duration(Some(3630)), "1h");
    }

    #[test]
    fn localized_durations_are_compact_with_western_digits() {
        use crate::i18n::Lang;
        assert_eq!(format_duration_lang(Lang::En, Some(90)), "1m 30s");
        assert_eq!(format_duration_lang(Lang::En, Some(3720)), "1h 2m");
        assert_eq!(format_duration_lang(Lang::Ar, Some(30)), "30ث");
        assert_eq!(format_duration_lang(Lang::Ar, Some(90)), "1د 30ث");
        assert_eq!(format_duration_lang(Lang::Ar, Some(3720)), "1س 2د");
        assert_eq!(format_duration_lang(Lang::Ar, Some(3600)), "1س");
        assert_eq!(format_duration_lang(Lang::Ar, Some(60)), "1د");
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
        assert_eq!(event_duration(1000, Some(-60), 9999), 0);
    }

    #[test]
    fn event_overlap_clips_to_range_and_handles_ongoing() {
        assert_eq!(event_overlap(1000, Some(3600), 9999, 1000, 2799), 1800);
        assert_eq!(event_overlap(1000, Some(3600), 9999, 2800, 4599), 1800);
        assert_eq!(event_overlap(1000, None, 1500, 1000, 1599), 500);
        assert_eq!(event_overlap(2000, Some(600), 9999, 0, 1999), 0);
    }
}
