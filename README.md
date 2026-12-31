<p align="center">
  <img src="docs/assets/banner-en.svg" width="100%" alt="Rasid — A calm, private time tracker for your desktop. Linux · Windows 10/11 · macOS 13+" />
</p>

<p align="center">
  <a href="README.ar.md">العربية</a> · English
</p>

<p align="center">
  <a href="LICENSE"><img alt="MIT license" src="https://shieldcn.dev/github/license/Saqr-Sayed/rasid.svg?variant=secondary" /></a>
  <a href="rust-toolchain.toml"><img alt="Rust 1.99.1" src="https://shieldcn.dev/badge/Rust-1.99.1.svg?variant=secondary&logo=rust" /></a>
</p>

<p align="center">
  <img src="docs/assets/screenshot-en.png" width="900" alt="Rasid desktop app — English overview with demo data" />
</p>

**Rasid** (راصد, “the observer”) keeps a quiet, local record of where your desktop time goes: the apps and windows you use, the media playing, the files you touch, and when your computer boots, sleeps, and wakes. It turns that into a clear timeline, a weekly review, and friendly nudges when you set limits. No account, no cloud, no telemetry — everything lives in one SQLite file on your machine.

It runs on Linux, Windows, and macOS with an Arabic-first, RTL-native interface and English support.

Media titles come from MPRIS-aware players on Linux, SMTC on Windows, and Music/Spotify via AppleScript on macOS; other players fall back to window titles.

## What you get

- **The big picture, fast.** Day, week, and month overviews with averages and a week-by-week rhythm chart, a searchable timeline, and weekly Insights with total time vs last week, top app/site/category, peak hour, longest block, app switches, night usage, goal progress, limit streaks, a 7×24 heatmap, and a virtualized weekly activity list.
- **Limits that stay friendly.** Daily limits for apps, sites, or categories — optionally scheduled to specific days and times — with an 80% heads-up, one-hour snooze, and throttled notifications. Weekly at-most/at-least goals show up as progress cards in Insights, and editable weekly review notes export with your CSV report.
- **Focus and summaries.** 25/45/60-minute focus sessions with a completion notification, plus scheduled desktop summaries every day at 21:00 or every Friday at 21:00.
- **Your data, your rules.** One-click SQLite backups, CSV/JSON export by date range, non-destructive JSON import (deduplicated), two-step restore from a validated backup with a sidecar copy, and 3/6/12-month or forever retention with manual pruning.
- **A desktop app, not a web page.** Native [Rune](https://github.com/anomalyco/rune) UI, tray/menu-bar icon, launch at login, custom categories and app/site names, archive and ignore lists, light/dark/system/high-contrast themes, and full keyboard navigation (`Ctrl+1..4`, `Ctrl+,`, `F`, `Esc`). The UI is verified through AT-SPI with Orca on GNOME.

## Screenshots

Demo data, dark theme.

| Insights | Analysis |
| --- | --- |
| <img src="docs/assets/screenshot-en-insights.png" alt="Insights" width="100%" /> | <img src="docs/assets/screenshot-en-analysis.png" alt="Analysis" width="100%" /> |
| **Activity timeline** | **Settings** |
| <img src="docs/assets/screenshot-en-timeline.png" alt="Activity timeline" width="100%" /> | <img src="docs/assets/screenshot-en-settings.png" alt="Settings" width="100%" /> |

## How it fits together

| Part | Role |
|---|---|
| `rasid-core` | Shared tracking logic, classifiers, and the SQLite database. |
| `rasid-daemon` | Linux background service on D-Bus: active-window tracking for your desktop, MPRIS media, files, and logind sessions. |
| `rasid-rune` | Native desktop app. On Linux it talks to the daemon over D-Bus and falls back to reading the database directly; on Windows and macOS it runs the tracker in-process. |
| `packaging/` | Desktop entry, icons, systemd user unit, GNOME Shell extension `rasid@saqr`, and KDE KWin script `kwin-rasid`. |

## Install and run

### Linux (any desktop environment)

You need Rust 1.99.1 (pinned in `rust-toolchain.toml`), `libxkbcommon0`, `libwayland-client0`, and a Vulkan driver or Rune's CPU fallback.

```sh
git clone https://github.com/Saqr-Sayed/rasid.git
cd rasid
./scripts/install.sh
```

The installer builds the release binaries, installs them and the desktop files under `~/.local`, sets up XDG autostart, starts the daemon, and installs the GNOME extension or KDE KWin script for your session. Rasid also completes this self-setup on first launch. On GNOME, log out and back in once to activate the extension.

Update an existing checkout with `./scripts/update.sh`. To build local AppImage or Flatpak bundles, see [docs/RELEASE.md](docs/RELEASE.md).

Closing the window hides Rasid to the tray/menu bar; on Linux the daemon keeps tracking even after you quit the UI. The tray icon uses StatusNotifierItem over D-Bus (GNOME needs an AppIndicator/KStatusNotifierItem extension to show it); if no tray host is available, launching `rasid-rune` again brings the window back.

### Windows 10/11

You need Rust 1.99.1 and the MSVC C++ build tools (Visual Studio Build Tools with the Desktop development with C++ workload).

```sh
cargo run -p rasid-rune
# release build:
cargo build --release -p rasid-rune
```

The tracker runs inside the desktop app (no separate service), with a tray icon and **Launch at login** in Settings. The release binary is `target\release\rasid-rune.exe`.

### macOS 13+

You need Rust 1.99.1 and Xcode Command Line Tools.

```sh
cargo run -p rasid-rune
```

For notifications and **Launch at login**, run from a bundled `.app`; see [docs/RELEASE.md](docs/RELEASE.md#macos) for the Rune bundling command and permissions. The tracker runs inside the app with a menu-bar icon. Window titles need Accessibility permission, and Music/Spotify playback needs Automation permission.

## Where your data lives

- Linux: `~/.local/share/rasid/activity.db` (Flatpak: `~/.var/app/com.saqr.rasid/data/rasid/activity.db`)
- Windows: `%LOCALAPPDATA%\rasid\activity.db`
- macOS: `~/Library/Application Support/rasid/activity.db`

Copy the database file to back it up, or stop the service and remove it to start fresh.

## Privacy

Rasid makes no background outbound network requests and includes no analytics or telemetry. It contacts GitHub's release API only when you press **Check now** in Settings → General to look for an update, and sends no local data. Your database and the Linux D-Bus connection stay local to your computer.

## Contributing

Bugs and small fixes are welcome. For larger changes, open an issue first so we can agree on the direction. See [CONTRIBUTING.md](CONTRIBUTING.md) for setup and test commands.

## License

[MIT](LICENSE) © 2026 Sayed Saqr.
