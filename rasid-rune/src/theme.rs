//! Rasid Nocturne visual identity: dark-first plum/ink surfaces with luminous rose,
//! apricot, mint and periwinkle accents. The light palette keeps the same structure.

use rune::Color;

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color,
    pub rail: Color,
    pub surface: Color,
    pub surface_soft: Color,
    pub border: Color,
    pub track: Color,
    pub ink: Color,
    pub ink_muted: Color,
    pub accent: Color,
    pub accent_ink: Color,
    pub accent_2: Color,
    pub positive: Color,
    pub info: Color,
    pub danger: Color,
    pub danger_soft: Color,
    pub shadow: Color,
}

pub fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            bg: Color::srgb(0x0d0c11),
            rail: Color::srgb(0x13121a),
            surface: Color::srgb(0x17151d),
            surface_soft: Color::srgb(0x211d2b),
            border: Color::srgb(0x282432),
            track: Color::srgb(0x2c2738),
            ink: Color::srgb(0xf5eff8),
            ink_muted: Color::srgb(0xa99bb4),
            accent: Color::srgb(0xff7597),
            accent_ink: Color::srgb(0x1c1015),
            accent_2: Color::srgb(0xffc48a),
            positive: Color::srgb(0x8ce0c0),
            info: Color::srgb(0xa7b4ff),
            danger: Color::srgb(0xf87171),
            danger_soft: Color::srgb(0x3a1d24),
            shadow: Color::srgb(0x000000).alpha(0.34),
        }
    } else {
        Palette {
            bg: Color::srgb(0xfaf3f0),
            rail: Color::srgb(0xfffdfc),
            surface: Color::srgb(0xffffff),
            surface_soft: Color::srgb(0xf4e9e4),
            border: Color::srgb(0xeadcd6),
            track: Color::srgb(0xeee0da),
            ink: Color::srgb(0x1f1a24),
            ink_muted: Color::srgb(0x6f6472),
            accent: Color::srgb(0xa51f41),
            accent_ink: Color::srgb(0xffffff),
            accent_2: Color::srgb(0x9a5a1f),
            positive: Color::srgb(0x197058),
            info: Color::srgb(0x4a63bd),
            danger: Color::srgb(0xb91c1c),
            danger_soft: Color::srgb(0xfef2f2),
            shadow: Color::srgb(0x3a1a24).alpha(0.10),
        }
    }
}


pub fn palette_for(theme: &str, system_dark: bool) -> Palette {
    match theme {
        "dark" => palette(true),
        "light" => palette(false),
        "contrast" => high_contrast(),
        _ => palette(system_dark),
    }
}

pub fn high_contrast() -> Palette {
    Palette {
        bg: Color::srgb(0x000000),
        rail: Color::srgb(0x000000),
        surface: Color::srgb(0x0a0a0a),
        surface_soft: Color::srgb(0x141414),
        border: Color::srgb(0x7c7c90),
        track: Color::srgb(0x6a6a7a),
        ink: Color::srgb(0xffffff),
        ink_muted: Color::srgb(0xc9c9d4),
        accent: Color::srgb(0xff94b3),
        accent_ink: Color::srgb(0x000000),
        accent_2: Color::srgb(0xffd3a1),
        positive: Color::srgb(0x8ff5d0),
        info: Color::srgb(0xb9c4ff),
        danger: Color::srgb(0xff8f8f),
        danger_soft: Color::srgb(0x2b0808),
        shadow: Color::srgb(0x000000).alpha(0.6),
    }
}

/// Built-in category slug for either the English key or its stored Arabic name.
pub fn builtin_key(name: &str) -> Option<&'static str> {
    match name.trim() {
        "media" | "وسائط" => Some("media"),
        "reading" | "قراءة" => Some("reading"),
        "games" | "ألعاب" => Some("games"),
        "entertainment" | "ترفيه" => Some("entertainment"),
        "productivity" | "إنتاجية" => Some("productivity"),
        "browsing" | "تصفح" => Some("browsing"),
        "social-media" | "سوشيال ميديا" => Some("social-media"),
        "other" | "أخرى" => Some("other"),
        "listening" | "استماع" => Some("listening"),
        _ => None,
    }
}

/// Built-in categories keep their old database colors until recolored; map those
/// defaults to the Nocturne palette while preserving genuine user overrides.
pub fn is_legacy_default(key: &str, color: &str) -> bool {
    let c = color.trim().to_ascii_lowercase();
    matches!(
        (key, c.as_str()),
        ("media", "#e94560" | "#ff5c8a")
            | ("reading", "#16a34a" | "#34d399")
            | ("games", "#9333ea" | "#c084fc")
            | ("entertainment", "#f59e0b" | "#fbbf24")
            | ("productivity", "#2563eb" | "#60a5fa")
            | ("browsing", "#64748b" | "#94a3b8")
            | ("social-media", "#db2777")
            | ("other", "#8a7f6e" | "#a8a29e")
            | ("listening", "#0d9488")
    )
}

/// Built-in category colour from the Nocturne palette (custom categories carry their own hex).
pub fn category_color(category: &str, dark: bool, custom: Option<&str>) -> Color {
    if let Some(hex) = custom.and_then(parse_hex) {
        return hex;
    }
    let key = builtin_key(category).unwrap_or_else(|| if category.is_empty() { "other" } else { category });
    let rgb = match (key, dark) {
        ("media", false) => 0xdd6b4d,
        ("media", true) => 0xff9f80,
        ("reading", false) => 0x2e9e7e,
        ("reading", true) => 0x8ce0c0,
        ("games", false) => 0x8b6ed6,
        ("games", true) => 0xc8b4f0,
        ("entertainment", false) => 0xc98a3e,
        ("entertainment", true) => 0xffc48a,
        ("productivity", false) => 0xe5486c,
        ("productivity", true) => 0xff7597,
        ("browsing", false) => 0x5c74c9,
        ("browsing", true) => 0xa7b4ff,
        ("social-media", false) => 0xc24780,
        ("social-media", true) => 0xf59ac4,
        ("listening", false) => 0x2b8fa8,
        ("listening", true) => 0x7fd6e8,
        ("other", false) => 0x8a7f8e,
        ("other", true) => 0x8c8199,
        (_, false) => 0x8a7f8e,
        (_, true) => 0x8c8199,
    };
    Color::srgb(rgb)
}

pub fn parse_hex(s: &str) -> Option<Color> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 && h.len() != 8 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    if h.len() == 6 {
        Some(Color::srgb(v))
    } else {
        Some(Color::srgba(v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Color, b: Color) -> f32 {
        let (la, lb) = (a.luminance(), b.luminance());
        let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    fn composite_over(fg: Color, bg: Color) -> Color {
        let a = fg.a.clamp(0.0, 1.0);
        Color {
            r: fg.r * a + bg.r * (1.0 - a),
            g: fg.g * a + bg.g * (1.0 - a),
            b: fg.b * a + bg.b * (1.0 - a),
            a: 1.0,
        }
    }

    #[test]
    fn high_contrast_palette_meets_wcag_ratios() {
        let p = high_contrast();
        for bg in [p.bg, p.surface, p.surface_soft] {
            assert!(contrast(p.ink, bg) >= 4.5, "ink on bg");
            assert!(contrast(p.ink_muted, bg) >= 4.5, "muted on bg");
            assert!(contrast(p.accent, bg) >= 4.5, "accent on bg");
            assert!(contrast(p.positive, bg) >= 4.5, "positive on bg");
            assert!(contrast(p.info, bg) >= 4.5, "info on bg");
            assert!(contrast(p.danger, bg) >= 4.5, "danger on bg");
            assert!(contrast(p.accent_2, bg) >= 4.5, "accent_2 on bg");
            assert!(contrast(p.border, bg) >= 3.0, "border on bg");
        }
        assert!(contrast(p.accent_ink, p.accent) >= 4.5);
        assert_eq!(palette_for("contrast", false).bg, high_contrast().bg);
        assert_eq!(palette_for("contrast", true).bg, high_contrast().bg);
        assert_eq!(palette_for("dark", false).bg, palette(true).bg);
        assert_eq!(palette_for("light", true).bg, palette(false).bg);
        assert_eq!(palette_for("system", true).bg, palette(true).bg);
        assert_eq!(palette_for("system", false).bg, palette(false).bg);
    }

    #[test]
    fn dark_and_light_palettes_meet_wcag_text_contrast() {
        for (name, p) in [("dark", palette(true)), ("light", palette(false))] {
            for bg in [p.bg, p.surface, p.surface_soft] {
                for (label, fg) in [
                    ("ink", p.ink),
                    ("muted", p.ink_muted),
                    ("accent", p.accent),
                    ("positive", p.positive),
                    ("info", p.info),
                    ("danger", p.danger),
                    ("accent_2", p.accent_2),
                ] {
                    assert!(contrast(fg, bg) >= 4.5, "{name} {label} on bg: {}", contrast(fg, bg));
                }
            }
            assert!(contrast(p.accent_ink, p.accent) >= 4.5, "{name} accent_ink on accent");
            assert!(contrast(p.danger, p.danger_soft) >= 4.5, "{name} danger on danger_soft");
        }
    }

    #[test]
    fn tinted_accent_surfaces_keep_text_contrast() {
        for (name, p) in [("dark", palette(true)), ("light", palette(false)), ("contrast", high_contrast())] {
            for (label, tint, base) in [
                ("warning banner", p.accent.alpha(0.10), p.bg),
                ("active tab", p.accent.alpha(0.08), p.surface),
                ("settings tab", p.accent.alpha(0.08), p.surface),
            ] {
                let bg = composite_over(tint, base);
                let ratio = contrast(p.accent, bg);
                assert!(ratio >= 4.5, "{name} {label}: {ratio}");
            }
        }
    }

    #[test]
    fn high_contrast_track_is_visible() {
        let p = high_contrast();
        for bg in [p.bg, p.surface] {
            assert!(contrast(p.track, bg) >= 3.0, "track on bg: {}", contrast(p.track, bg));
        }
    }

    #[test]
    fn custom_and_fallback_category_colors() {
        assert!(parse_hex("#16a34a").is_some());
        assert!(parse_hex("nope").is_none());
        assert_eq!(category_color("media", true, None), Color::srgb(0xff9f80));
        assert_eq!(category_color("وسائط", true, None), Color::srgb(0xff9f80));
        assert_eq!(category_color("weird", false, Some("#112233")), parse_hex("#112233").unwrap());
        assert!(palette(true).bg != palette(false).bg);
        assert_eq!(palette(true).accent, Color::srgb(0xff7597));
    }

    #[test]
    fn legacy_database_defaults_map_to_nocturne_but_user_overrides_survive() {
        assert_eq!(builtin_key("وسائط"), Some("media"));
        assert_eq!(builtin_key("استماع"), Some("listening"));
        assert!(is_legacy_default("media", "#e94560"));
        assert!(is_legacy_default("productivity", "#2563eb"));
        assert!(!is_legacy_default("media", "#112233"));
        assert_eq!(category_color("listening", true, None), Color::srgb(0x7fd6e8));
        assert_eq!(category_color("media", true, Some("#112233")), parse_hex("#112233").unwrap());
    }
}
