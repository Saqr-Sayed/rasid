//! Arabic/English UI strings (`rasid-rune/i18n`).

use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Ar,
    En,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::Ar => "ar",
            Lang::En => "en",
        }
    }

    pub fn is_rtl(self) -> bool {
        matches!(self, Lang::Ar)
    }
}

/// Resolve the stored `language` setting (`auto`/`ar`/`en`), falling back to
/// the system locale with Arabic as the default.
pub fn resolve_lang(setting: &str) -> Lang {
    match setting.trim().to_ascii_lowercase().as_str() {
        "ar" => Lang::Ar,
        "en" => Lang::En,
        _ => {
            let locale = std::env::var("LC_ALL")
                .or_else(|_| std::env::var("LC_MESSAGES"))
                .or_else(|_| std::env::var("LANG"))
                .unwrap_or_default()
                .to_ascii_lowercase();
            if locale.starts_with("en") { Lang::En } else { Lang::Ar }
        }
    }
}

fn table(lang: Lang) -> &'static HashMap<String, String> {
    static AR: OnceLock<HashMap<String, String>> = OnceLock::new();
    static EN: OnceLock<HashMap<String, String>> = OnceLock::new();
    match lang {
        Lang::Ar => AR.get_or_init(|| parse(include_str!("../i18n/ar.json"))),
        Lang::En => EN.get_or_init(|| parse(include_str!("../i18n/en.json"))),
    }
}

fn parse(src: &str) -> HashMap<String, String> {
    serde_json::from_str(src).unwrap_or_default()
}

/// Localized string; unknown keys return the key unchanged.
pub fn t(lang: Lang, key: &str) -> String {
    match key {
        "app.banner.dismiss" => return if lang == Lang::Ar { "إخفاء" } else { "Dismiss" }.to_string(),
        "app.viewAll" => return if lang == Lang::Ar { "عرض الكل" } else { "View all" }.to_string(),
        "timeline.now" => return if lang == Lang::Ar { "الآن" } else { "Now" }.to_string(),
        "settings.startup.label" => {
            return if lang == Lang::Ar { "التشغيل عند تسجيل الدخول" } else { "Launch at login" }.to_string()
        }
        "settings.startup.hint" => {
            return if lang == Lang::Ar {
                "تشغيل راصد تلقائياً عند تسجيل الدخول"
            } else {
                "Start Rasid automatically when you sign in"
            }
            .to_string()
        }
        "app.tagline.overview" => {
            return if lang == Lang::Ar { "نظرة سريعة على إيقاعك" } else { "A quick look at your rhythm" }.to_string()
        }
        "app.tagline.analysis" => {
            return if lang == Lang::Ar { "أين يذهب وقتك؟" } else { "Where your time goes" }.to_string()
        }
        "app.tagline.timeline" => {
            return if lang == Lang::Ar { "سجل نشاطك لحظة بلحظة" } else { "Your activity, moment by moment" }.to_string()
        }
        "overview.breakdown" => {
            return if lang == Lang::Ar { "توزيع الوقت" } else { "Time breakdown" }.to_string()
        }
        "overview.topApps" => {
            return if lang == Lang::Ar { "أكثر التطبيقات" } else { "Top apps" }.to_string()
        }
        "overview.vsAverage" => {
            return if lang == Lang::Ar { "عن المتوسط" } else { "vs average" }.to_string()
        }
        "category.social-media" => {
            return if lang == Lang::Ar { "سوشيال ميديا" } else { "Social media" }.to_string()
        }
        "category.listening" => {
            return if lang == Lang::Ar { "استماع" } else { "Listening" }.to_string()
        }
        "setup.gnome_relogin" => {
            return if lang == Lang::Ar {
                "أُضيفت إضافة GNOME. سجّل الخروج ثم الدخول مجدداً لتفعيل تتبّع النوافذ."
            } else {
                "The GNOME extension is installed. Log out and sign back in to activate window tracking."
            }
            .to_string()
        }
        _ => {}
    }
    table(lang).get(key).cloned().unwrap_or_else(|| key.to_string())
}

/// Localized string with `{name}` placeholders replaced.
pub fn tf(lang: Lang, key: &str, args: &[(&str, &str)]) -> String {
    let mut s = t(lang, key);
    for (name, value) in args {
        s = s.replace(&format!("{{{name}}}"), value);
    }
    s
}

/// Display integer digits: Western digits in every locale.
pub fn num(_lang: Lang, n: i64) -> String {
    n.to_string()
}

/// CLDR plural category for Arabic and English.
pub fn plural_form(lang: Lang, n: i64) -> &'static str {
    let n = n.abs();
    match lang {
        Lang::En => if n == 1 { "one" } else { "other" },
        Lang::Ar => match n {
            0 => "zero",
            1 => "one",
            2 => "two",
            _ if (3..=10).contains(&(n % 100)) => "few",
            _ if (11..=99).contains(&(n % 100)) => "many",
            _ => "other",
        },
    }
}

/// Pluralized string with localized `{n}` and extra placeholders.
pub fn tf_count(lang: Lang, key_base: &str, n: i64, args: &[(&str, &str)]) -> String {
    let table = table(lang);
    let form_key = format!("{key_base}.{}", plural_form(lang, n));
    let mut s = table
        .get(&form_key)
        .or_else(|| table.get(&format!("{key_base}.other")))
        .cloned()
        .unwrap_or_else(|| t(lang, key_base));
    s = s.replace("{n}", &num(lang, n));
    for (name, value) in args {
        s = s.replace(&format!("{{{name}}}"), value);
    }
    s
}

/// Pluralized string whose only placeholder is localized `{n}`.
pub fn t_count(lang: Lang, key_base: &str, n: i64) -> String {
    tf_count(lang, key_base, n, &[])
}

/// Display label for a category key (built-in keys map through `category.*`).
pub fn category_label(lang: Lang, key: &str) -> String {
    if key.is_empty() {
        return t(lang, "category.other");
    }
    let slug = crate::theme::builtin_key(key).unwrap_or(key);
    let lookup = format!("category.{slug}");
    let translated = t(lang, &lookup);
    if translated != lookup { translated } else { key.to_string() }
}

/// System-event label: `event.<detail>` when translated, else the detail.
pub fn event_label(lang: Lang, detail: &str) -> String {
    let lookup = format!("event.{detail}");
    let translated = t(lang, &lookup);
    if translated != lookup { translated } else { detail.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arabic_and_english_placeholders() {
        let ar = tf(Lang::Ar, "timeline.empty.results", &[("q", "rasid")]);
        assert!(ar.contains("rasid"));
        assert!(ar.contains("لا نتائج"));
        let en = tf(Lang::En, "analysis.section.items", &[("n", "3")]);
        assert_eq!(en, "3 items");
    }

    #[test]
    fn western_digits_and_cldr_plurals() {
        assert_eq!(num(Lang::En, 1234), "1234");
        assert_eq!(num(Lang::Ar, 0), "0");
        assert_eq!(num(Lang::Ar, 1234), "1234");
        assert_eq!(num(Lang::Ar, -5), "-5");
        for (n, form) in [
            (0, "zero"),
            (1, "one"),
            (2, "two"),
            (3, "few"),
            (10, "few"),
            (11, "many"),
            (99, "many"),
            (100, "other"),
            (101, "other"),
            (103, "few"),
        ] {
            assert_eq!(plural_form(Lang::Ar, n), form, "Arabic n={n}");
        }
        assert_eq!(plural_form(Lang::En, 1), "one");
        assert_eq!(plural_form(Lang::En, 0), "other");
        assert_eq!(plural_form(Lang::En, 2), "other");
        assert_eq!(t_count(Lang::Ar, "insights.days", 1), "يوم واحد");
        assert_eq!(t_count(Lang::Ar, "insights.days", 2), "يومان");
        assert_eq!(t_count(Lang::Ar, "insights.days", 0), "0 يوم");
        assert_eq!(t_count(Lang::Ar, "insights.days", 3), "3 أيام");
        assert_eq!(t_count(Lang::Ar, "insights.days", 11), "11 يوماً");
        assert_eq!(t_count(Lang::En, "timeline.eventCount", 1), "1 event");
        assert_eq!(t_count(Lang::En, "timeline.eventCount", 2), "2 events");
        assert_eq!(
            tf_count(Lang::Ar, "insights.limitDaily", 45, &[("minutes", &num(Lang::Ar, 45))]),
            "الحد اليومي: 45 دقيقة"
        );
        assert_eq!(
            tf_count(Lang::Ar, "insights.limitDaily", 3, &[("minutes", &num(Lang::Ar, 3))]),
            "الحد اليومي: 3 دقائق"
        );
    }

    #[test]
    fn labels_fall_back_for_custom_names() {
        assert_eq!(category_label(Lang::En, "media"), "Media");
        assert_eq!(category_label(Lang::En, "وسائط"), "Media");
        assert_eq!(category_label(Lang::Ar, "media"), "وسائط");
        assert_eq!(category_label(Lang::En, "سوشيال ميديا"), "Social media");
        assert_eq!(category_label(Lang::En, "استماع"), "Listening");
        assert_eq!(category_label(Lang::En, "custom"), "custom");
        assert_eq!(event_label(Lang::En, "boot"), "System boot");
        assert_eq!(event_label(Lang::En, "custom_event"), "custom_event");
    }

    #[test]
    fn explicit_language_setting_wins() {
        assert_eq!(resolve_lang("ar"), Lang::Ar);
        assert_eq!(resolve_lang("en"), Lang::En);
        assert_eq!(resolve_lang("auto"), resolve_lang(""));
    }
}
