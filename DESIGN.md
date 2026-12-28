---
name: Rasid
description: Rasid Nocturne visual identity for the native Rune desktop frontend
colors:
  bg: "#0d0c11"
  rail: "#13121a"
  surface: "#17151d"
  surface-soft: "#211d2b"
  border: "#282432"
  ink: "#f5eff8"
  ink-muted: "#a99bb4"
  accent: "#ff7597"
  accent-ink: "#1c1015"
  accent-2: "#ffc48a"
  positive: "#8ce0c0"
  info: "#a7b4ff"
  danger: "#f87171"
  light-bg: "#faf3f0"
  light-surface: "#ffffff"
  light-ink: "#1f1a24"
  light-accent: "#e5486c"
  high-contrast-bg: "#000000"
  high-contrast-ink: "#ffffff"
  high-contrast-accent: "#ff94b3"
typography:
  family: "Cairo, ui-monospace"
  body: "13–14px / 500–700"
  title: "20px / 900"
  metric: "22–34px / 800–900"
rounded:
  rail: "18px"
  panel: "14px"
  control: "10–12px"
  pill: "999px"
components:
  sidebar:
    width: "64px"
    content: "Day Stack SVG mark (46px at 3x) + icon rail"
  panel:
    backgroundColor: "{colors.surface}"
    border: "1px solid {colors.border}"
    rounded: "{rounded.panel}"
    shadow: "soft two-layer ink shadow"
  focus-chip:
    shortcut: "F"
    rounded: "{rounded.pill}"
  theme-options:
    - "system (follows Rune system_dark)"
    - "light"
    - "dark"
    - "contrast (WCAG AA: text ≥4.5:1, borders ≥3:1)"
---

# Design Notes

- Arabic RTL is the default; English shares the same layout and tokens.
- Surfaces are dark-first plum/ink with rose, apricot, mint, and periwinkle accents;
  light and dedicated high-contrast palettes live in `rasid-rune/src/theme.rs`.
- The app icon is the Day Stack concept. The sidebar renders the base artwork from
  `rasid-rune/assets/logo.svg` without its rounded-square tile.
- Keyboard paths: `Ctrl+1..4` views, `Ctrl+,` Settings, `F` Focus, `Esc` close
  Settings; Settings shows a shortcut legend and controls expose accessibility hints.
- Motion is restrained; prefers-reduced-motion is respected by Rune and the app.
