<p align="center">
  <img src="../docs/assets/banner-en.svg" width="100%" alt="Rasid — A calm, private time tracker for your desktop. Linux · Windows 10/11 · macOS 13+" />
</p>

<p align="center">
  <img src="../docs/assets/screenshot-en.png" width="900" alt="Rasid desktop app — English overview with demo data" />
</p>

# rasid-rune

Native [Rune](https://github.com/anomalyco/rune) frontend for Rasid on Linux,
Windows 10/11, and macOS 13+. On Linux it talks to the daemon over D-Bus
(`com.saqr.rasid`) and falls back to the local SQLite database; the daemon
supports GNOME, KDE, Hyprland, Sway, X11 desktops, and an idle fallback. On
Windows and macOS it uses the local SQLite database directly and runs the
tracker in-process (foreground window, idle, SMTC/AppleScript media, file
watcher, power and session events). All platforms show a tray/menu-bar icon.
Aggregation and formatting helpers live in `src/logic/`.

The "Rasid Nocturne" identity leads with a near-black plum canvas, luminous rose
and apricot/mint/periwinkle accents, a side rail, and a radial time breakdown.
Cairo is embedded for Arabic/Latin text; the default language is Arabic (RTL),
with dark/light/system/high-contrast themes and English in Settings.

Features include a weekly **Insights** page (week-over-week totals, top app/site/
category, peak hour, longest block, switches, night usage, weekly goal progress,
limit streaks) and persistent **Focus** sessions (25/45/60 minutes, toolbar
countdown, completion notice). Limits support weekday/time windows, an 80%
warning, and one-hour snooze; weekly at-most/at-least goals are edited in
Settings. Insights includes a weekly review note and Settings includes backup,
range CSV export, confirmed restore with sidecar copy, retention pruning, and
maintenance error feedback. An unreadable database shows a storage-error banner
instead of crashing the UI.

Discovery: 7×24 activity heatmap, a virtualized weekly activity list, idle/away detection,
keyword/regex auto-categorization rules, and Arabic/English natural-language timeline search. Desktop integration:
over-limit desktop notifications throttled to once per 10
minutes per limit, and a Launch at login toggle in Settings (on Linux it toggles
the daemon's XDG autostart entry via `rasid-daemon --install/--uninstall`).
Closing the window hides Rasid to the tray; on Linux the daemon keeps tracking
even after the UI quits.

Accessibility and performance: `Ctrl+1..4` view shortcuts, `Ctrl+,` Settings,
`F` Focus toggle, `Esc` close Settings (with hints in Settings), a WCAG-tested
high-contrast theme, Arabic CLDR pluralization and Western digits, an
incremental Insights cache keyed by the DB activity revision (no 14-day refetch
on idle polls), and a startup snapshot benchmark under 200 ms on 100k rows.
Scheduled daily/weekly summary notifications run from the daemon at 21:00 local
(daily) or Friday 21:00 (weekly); Settings also has a reset-snoozes control for
limit alerts.

## Screenshots

Demo data, dark theme.

| Insights | Analysis |
| --- | --- |
| <img src="../docs/assets/screenshot-en-insights.png" alt="Insights" width="100%" /> | <img src="../docs/assets/screenshot-en-analysis.png" alt="Analysis" width="100%" /> |
| **Activity timeline** | **Settings** |
| <img src="../docs/assets/screenshot-en-timeline.png" alt="Activity timeline" width="100%" /> | <img src="../docs/assets/screenshot-en-settings.png" alt="Settings" width="100%" /> |

## Build and run

Rune requires Rust 1.99.1 (pinned in the workspace `rust-toolchain.toml`).

```bash
cargo run -p rasid-rune
cargo test -p rasid-rune
```

Linux runtime libraries for the window: `libxkbcommon0`, `libwayland-client0`
(plus a Vulkan driver or the CPU fallback). The tray uses StatusNotifierItem over
D-Bus (no appindicator library); GNOME needs an AppIndicator/KStatusNotifierItem
extension to display it. On Linux, launching the app self-installs the bundled
GNOME extension or KDE KWin script, starts `rasid-daemon`, and registers XDG
autostart; on GNOME first activation needs one logout/login and the app posts a
notification. `./scripts/install.sh` remains available for a full install (see
root README); the daemon owns window/media/session tracking and the XDG
autostart entry. Desktop window backends: GNOME Shell extension, KDE KWin
script, Hyprland socket, Sway `$SWAYSOCK`, X11 `_NET_ACTIVE_WINDOW`
(XFCE/Cinnamon/MATE/Plasma X11), COSMIC fallback to X11/idle.

On Windows 10/11, install the MSVC C++ build tools (Visual Studio Build Tools
with the Desktop development with C++ workload), then build with
`cargo build --release -p rasid-rune` (`target\release\rasid-rune.exe`).
Closing the window hides Rasid in the tray while tracking continues; quit from
the tray menu to stop it. Data lives at `%LOCALAPPDATA%\rasid\activity.db`, and
no D-Bus or separate daemon is used.

On macOS 13+, install the Xcode Command Line Tools and build with
`cargo build --release -p rasid-rune`. The in-process tracker reads window titles
with Accessibility permission (without it titles are empty), polls Music/Spotify
via AppleScript (Automation permission; other players use window titles), and
shows a menu-bar icon. Notifications and **Launch at login** only work when the
app runs from a bundled `.app` (`rune bundle`, see the root README). Data lives
at `~/Library/Application Support/rasid/activity.db`; no D-Bus or separate daemon
is used.

## Headless snapshots

```bash
cargo run -p rasid-rune -- --snap /tmp/rasid-overview.png --scene overview --size 1400x900
```

Scenes: `overview`, `overview-week`, `overview-month`, `insights`, `analysis`,
`analysis-content`, `timeline`, `settings`, `english`, `dark`, `light`.
