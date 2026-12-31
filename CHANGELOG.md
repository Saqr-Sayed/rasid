# Changelog

All notable changes to Rasid, per release (tags `v1`, `v2`, …).

## v1.0.0 — 2026-12-31

- Full-text activity search backed by an SQLite FTS5 trigram index, with literal substring fallback for short queries.
- In-app update downloads verify the published release asset against `SHA256SUMS` before installation; release artifacts remain unsigned.
- Locale-aware week start: Arabic weeks begin Saturday, English weeks begin Monday, with unambiguous English week labels.
- UI polish: sidebar and update tooltips, 12px minimum helper text, scroll edge fades, Page Up/Page Down navigation, timeline reveal-to-selected-event, consistent Enter-to-save forms, and an actionable empty Insights state.
- Daemon D-Bus handlers now run blocking SQLite work through the captured Tokio runtime handle, fixing frontend loading hangs.

- In-app updates: check manually from Settings → General → Updates (no background network requests); when a newer GitHub release with a matching platform asset exists, an update button appears above Settings in the sidebar; pressing it downloads, installs, and relaunches Rasid for Linux tar/AppImage, Flatpak, Windows, and macOS (with a release tag/version guard in CI).
- Adopt the native **Rune** desktop frontend with the "Rasid Nocturne" identity
  (Arabic RTL / English, light / dark / system themes, notifications,
  launch at login).
- Remove the Tauri/Vue frontend and the GTK prototype; the Rune app is the sole desktop frontend.
- Multi-platform releases: Windows 10/11 and macOS 13+ join Linux, with an in-process tracker and tray/menu-bar icon on Windows/macOS and the background daemon on Linux.
- Linux desktop environment support: GNOME Shell extension, KDE KWin script (`kwin-rasid`), Hyprland, Sway, X11 (XFCE/Cinnamon/MATE/Plasma X11), COSMIC via X11/idle fallback, XDG autostart (`rasid-daemon --install/--uninstall`), and StatusNotifierItem tray on all desktops.
- Linux first-launch self-setup in the app: bundled GNOME extension / KDE KWin script install+enable, daemon start, XDG autostart registration, and a notification asking GNOME users to log out and back in to activate the extension. Version 1.0.0.
- Add declarative overview, calmer settings layouts, and background refresh
  optimisations.
- Add a weekly **Insights** view (comparison with last week, top app/site/
  category, peak hour, longest block, switches, night usage) and persistent
  **Focus** sessions with a toolbar countdown and completion notification.
- Add per-limit weekday/time schedules, 80% approaching-limit warnings, one-hour
  alert snoozing, weekly at-most/at-least goals, and daily limit streaks in
  Insights.
- Add idle/away detection with configurable threshold, keyword/regex
  auto-categorization rules, Arabic/English natural-language timeline search,
  and a 7×24 activity heatmap in Insights.
- Usage-time accuracy: clamp negative durations, count ongoing sessions in
  totals/reports/content/summaries, allocate cross-midnight and week-boundary
  sessions to the right day/hour buckets, flush away time on sleep/logout/
  power-off, and add desktop idle probes for KDE, Hyprland, Sway, and X11
  (ScreenSaver DBus / logind IdleHint / XScreenSaver).
- Add data ownership tools: SQLite backup, range CSV export, confirmed restore
  with sidecar backup, optional retention pruning, weekly review notes in
  Insights, and a storage-error banner for unreadable databases.
- Track MPRIS changes while a media window stays focused, so each track/episode
  gets its own closed row and series overrides follow the effective media title.
- Escape LIKE wildcards in timeline search and match friendly names, sites,
  categories, series, episodes, and system details.
- Add scheduled daily (21:00) and weekly (Friday 21:00) summary notifications from
  the daemon, plus a Settings action to reset snoozed limit alerts.
- Add portable JSON backup export and non-destructive deduplicated JSON import
  alongside SQLite backup/restore and CSV export.
- Add Linux packaging support for **AppImage** (`scripts/package-appimage.sh`, portable with stable daemon path) and **Flatpak** (`packaging/flatpak/com.saqr.rasid.yml`, `scripts/package-flatpak.sh`, Flatpak-aware autostart and systemd skip), plus AppStream metainfo and GitHub Actions release jobs for both formats.
- Add `scripts/install.sh` for repeatable release installation, `scripts/update.sh`
  for checkout updates, and a GitHub Actions CI workflow (clippy + workspace tests).
- Accessibility and performance polish: full keyboard shortcuts with hints,
  AT-SPI/Orca verification on GNOME 51 (`scripts/atspi-smoke.py`),
  high-contrast theme with tested WCAG ratios, Arabic CLDR plurals and
  Western digits across locales, incremental Insights caching by activity revision,
  virtualized Insights activity lists, and a 100k-row startup snapshot budget
  under 200 ms.

## v1 — 2026-08-15

First stable release.

**Platforms**: Linux (GNOME) and Windows.

**Added**
- App & window tracking with friendly names and per-app overrides
- Media tracking: MPRIS (Linux, mime-based watching/listening) and SMTC (Windows)
- File event tracking in Desktop/Documents/Downloads/Pictures/Videos/Music (shared watcher, 3s debounce)
- System session events: boot, login, sleep, wake, power-off, logout
- Analytics: timeline, daily/weekly overview + averages, per-app reports, series/episode trees, search
- Controls: per-app/site limits with alerts, categories, archive & ignore
- Arabic + English UI, follow-system theming, desktop notifications
- SQLite storage, 100+ unit tests, Windows CI (smoke test + installer builds)
- Release artifacts: Windows NSIS/MSI installers, Linux DEB/RPM + daemon tarball