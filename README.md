# راصد · Rasid

[العربية](README.ar.md) · English

[![License](https://img.shields.io/github/license/Saqr-Sayed/rasid)](LICENSE)

**Rasid** (راصد, “the observer”) is a quiet time tracker for Linux, Windows 10/11, and macOS 13+ desktops. It keeps a private record of where your day actually went — apps and open windows, media you play, files you touch, and when your machine boots, sleeps, and wakes — and turns that record into a clear timeline and overview.

Everything stays in a single SQLite file on your computer. No account, no cloud, no telemetry.

## What it tracks

- **Apps and windows** — every foreground window, with start and end times and friendly app names you can override.
- **Media** — the actual track, film, or episode playing in MPRIS-aware players on Linux, SMTC-aware players on Windows, and Music/Spotify via AppleScript on macOS, such as Spotify, VLC, and mpv.
- **Files** — creates, deletes, and renames in Desktop, Documents, Downloads, Pictures, Videos, and Music, grouped into short summaries.
- **Sessions** — boot, login, logout, lock, sleep, wake, and power-off events.

## What you get

- A daily, weekly, and monthly overview with averages and a week-by-week rhythm chart.
- Weekly **Insights**: total time vs last week, top app/site/category, peak hour, longest block, app switches, night usage, goal progress, consecutive-day limit streaks, a 7×24 heatmap, and a virtualized weekly activity list.
- **Weekly goals** for apps, sites, or categories with at-most/at-least targets shown as progress cards in Insights, plus editable weekly review notes exported with your CSV report.
- **Data ownership**: one-click SQLite backup, range-limited CSV and JSON export, non-destructive JSON import (deduplicated), two-step confirmed restore from a validated backup (always saving a sidecar backup first), optional 3/6/12-month log retention with manual pruning, and a clear startup banner if the database is unreadable.
- **Focus sessions** from the toolbar with 25/45/60-minute lengths and a completion notification.
- An activity timeline that you can filter by period and search.
- Reports by category, app, site, and series/episode, plus a series tree for shows and films.
- Daily limits per app, site, or category with optional weekday and time-of-day windows, an 80% approaching-limit warning, a one-hour snooze on alerts, and notifications throttled per limit.
- Categories, custom names, archive and ignore lists — all editable from Settings.
- Arabic and English interfaces with localized Arabic plurals and digits, light/dark/system/high-contrast themes, and a launch-at-login toggle.
- Scheduled daily (21:00) or weekly (Friday 21:00) desktop summaries with top app and category, plus a one-click reset for snoozed limit alerts in Settings.
- Full keyboard shortcuts: `Ctrl+1..4` switch views, `Ctrl+,` toggles Settings, `F` starts/stops Focus, and `Esc` closes Settings, with shortcut hints in Settings. The Rune UI was verified through AT-SPI with Orca on GNOME 51 (`scripts/atspi-smoke.py`).

Closing the window hides Rasid to the tray/menu bar on all platforms. On Linux, the background daemon keeps collecting activity even after you quit; on Windows and macOS, the in-process tracker keeps collecting until you choose **Quit**.

## How it fits together

| Part | What it does |
|---|---|
| `rasid-core` | Shared tracking logic, classifiers, and the SQLite database. |
| `rasid-daemon` | Linux background service on D-Bus: watches the active window through the best available desktop backend, MPRIS media, files, and logind sessions. |
| `rasid-rune` | Native [Rune](https://github.com/anomalyco/rune) desktop app. On Linux it uses the daemon over D-Bus and falls back to reading the database directly; on Windows and macOS it uses the local database and runs the tracker in-process. All three platforms have a tray/menu-bar icon. |
| `packaging/` | Linux desktop entry, icons, systemd user unit, GNOME Shell extension `rasid@saqr`, and KDE KWin script `kwin-rasid`. |

## Build and install (Linux — any desktop environment)

You need Rust 1.99.1 (pinned in `rust-toolchain.toml`), `libxkbcommon0`, `libwayland-client0`, and a Vulkan driver or Rune's CPU fallback. No extra tray library is needed: the tray uses StatusNotifierItem over D-Bus.

```sh
./scripts/install.sh
```

The script builds the release binaries, installs them and the desktop assets into `~/.local`, writes the XDG autostart entry (`~/.config/autostart/rasid.desktop`), and starts the daemon for the current session. It installs the GNOME extension files (and enables the extension when `gnome-extensions` is available) and, on KDE/Plasma sessions, installs and enables the `kwin-rasid` KWin script. To update an existing git checkout, run `./scripts/update.sh` (pulls, reinstalls, and restarts the daemon).

On first launch, `rasid-rune` also self-installs the bundled GNOME extension or KDE KWin script, enables it, starts `rasid-daemon` if needed, and registers the XDG autostart entry. On GNOME, the extension becomes active after you log out and sign back in; Rasid posts a notification reminding you.

Packaged Linux downloads:
- **AppImage**: `chmod +x rasid-v2-linux-x86_64.AppImage && ./rasid-v2-linux-x86_64.AppImage`. Portable, unsandboxed, uses the host data path and copies the bundled daemon to `~/.local/share/rasid/bin/rasid-daemon` for autostart.
- **Flatpak**: `flatpak install --user ./rasid-v2-linux-x86_64.flatpak && flatpak run com.saqr.rasid`. Sandboxed; data lives in `~/.var/app/com.saqr.rasid/data/rasid/activity.db`, and the manifest grants `--filesystem=home` for host extension/autostart self-setup. X11/GNOME/KDE are the supported Flatpak backends (Hyprland/Sway may be limited by sandboxing).

Build packaged bundles locally with `./scripts/package-appimage.sh v2` and `./scripts/package-flatpak.sh v2` (see [docs/RELEASE.md](docs/RELEASE.md)).

You can also build and install manually:

```sh
cargo build --release -p rasid-rune -p rasid-daemon
mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons/hicolor
cp target/release/rasid-rune target/release/rasid-daemon ~/.local/bin/
cp packaging/com.saqr.rasid.desktop ~/.local/share/applications/
cp -r packaging/icons/hicolor/* ~/.local/share/icons/hicolor/
~/.local/bin/rasid-daemon --install
```

Window tracking probes the backends and uses the first working one for your session:

| Desktop | Backend |
|---|---|
| GNOME | GNOME Shell extension `rasid@saqr` |
| KDE Plasma (Wayland and X11) | KWin script `kwin-rasid` |
| Hyprland | Hyprland socket (`hyprctl` fallback) |
| Sway | `$SWAYSOCK` i3-ipc |
| XFCE, Cinnamon, MATE, Plasma/X11 | X11 `_NET_ACTIVE_WINDOW` |
| COSMIC | Falls back to X11 when XWayland is available, otherwise idle |

Manual backend setup (optional; the app does this automatically on launch): install the GNOME extension with `cp -r packaging/rasid@saqr ~/.local/share/gnome-shell/extensions/ && gnome-extensions enable rasid@saqr` (log out and back in if GNOME does not load it immediately). On KDE, copy `packaging/kwin-rasid` to `~/.local/share/kwin/scripts/kwin-rasid` and enable `kwin-rasid` in System Settings → Window Management → KWin Scripts. Launch **راصد** from your app grid, or run `rasid-rune`.

The tray icon uses StatusNotifierItem over D-Bus and works on KDE, XFCE, Cinnamon, MATE, and StatusNotifier-aware bars such as Waybar; GNOME needs an AppIndicator/KStatusNotifierItem extension to show it. Closing the window hides Rasid to the tray; if no tray host is available, launching `rasid-rune` again brings the existing window back. Use **Launch at login** in Settings (or `rasid-daemon --install` / `--uninstall`) to toggle the XDG autostart entry. The `packaging/rasid.service` systemd user unit is a fallback for systems without XDG autostart (`After=default.target`, `WantedBy=default.target`); do not enable both it and the autostart entry at once.

Check that the daemon is running:

```sh
pgrep -a rasid-daemon
sqlite3 ~/.local/share/rasid/activity.db \
  "SELECT detail, datetime(start_time, 'unixepoch')
   FROM activity_logs WHERE event_type = 'system'
   ORDER BY id DESC LIMIT 10;"
```

## Build and run (Windows 10/11)

You need Rust 1.99.1 (pinned in `rust-toolchain.toml`) and the MSVC C++ build tools (Visual Studio Build Tools with the Desktop development with C++ workload).

```sh
cargo run -p rasid-rune
cargo build --release -p rasid-rune
```

The release binary is `target\release\rasid-rune.exe`. Windows has no separate daemon: the desktop app tracks the foreground window, idle time, media sessions, file changes, and session events itself, and adds a tray icon to reopen the window or quit. Enable **Launch at login** in Settings to start Rasid with Windows.

## Build and run (macOS 13+)

You need Rust 1.99.1 (pinned in `rust-toolchain.toml`) and Xcode Command Line Tools. For development, `cargo run -p rasid-rune` works, but notification and launch-at-login testing requires a bundled `.app`:

```sh
cargo install --git https://github.com/anomalyco/rune --rev fe9b5cfd5409a32d66958d3ecad4645197ae2c75 rune-cli
rune bundle -p rasid-rune --bin rasid-rune --name راصد --id com.saqr.rasid \
  --version 2.0.0 --icon rasid-rune/assets/icon.png --min-macos 13.0 \
  --usage NSAppleEventsUsageDescription="Rasid reads the current track name from Music and Spotify." \
  --format app --sign-identity - --out-dir target/bundle
```

macOS has no separate daemon: the desktop app tracks the foreground window (window titles require Accessibility permission in System Settings → Privacy & Security → Accessibility), idle time, Music/Spotify playback via AppleScript Automation permission, files, and session events, with a menu-bar icon. Notifications only work when running the `.app` bundle, and launch at login requires macOS 13+ (bundled app). Other media players rely on their window titles.

## Where your data lives

- Database on Linux: `~/.local/share/rasid/activity.db` (Flatpak: `~/.var/app/com.saqr.rasid/data/rasid/activity.db`)
- Database on Windows: `%LOCALAPPDATA%\rasid\activity.db`
- Database on macOS: `~/Library/Application Support/rasid/activity.db`
- Service logs (Linux): session logs for the autostart daemon, or `journalctl --user -u rasid.service` when using the systemd unit

To back up everything, copy the database file. To start fresh, stop the service and remove it.

## Privacy

Rasid makes no outbound network requests and includes no analytics SDK. The D-Bus connection (on Linux) and SQLite database are local to your machine.

## Contributing

Bugs and small fixes are welcome. For larger changes, please open an issue first so we can agree on the direction. See [CONTRIBUTING.md](CONTRIBUTING.md) for setup and test commands.

## License

[MIT](LICENSE) © 2026 Sayed Saqr.
