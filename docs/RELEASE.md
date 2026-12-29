# Rasid — Build & Release

## Linux

### Build

Prerequisites: Rust 1.99.1 via rustup (pinned in `rust-toolchain.toml`).
No Node.js, WebKit or GTK development packages are needed.

```sh
cargo build --release -p rasid-rune -p rasid-daemon
```

Outputs:
- `target/release/rasid-rune` — native Rune desktop frontend
- `target/release/rasid-daemon` — tracker D-Bus service

Runtime libraries for Rune: `libxkbcommon0` and `libwayland-client0` (plus a
Vulkan driver or the CPU fallback).

### Release assets

Every release is tagged `v1`, `v2`, … and should ship:

| Asset | Source |
|-------|--------|
| `rasid-<tag>-linux-x86_64` | `target/release/rasid-rune` (renamed) |
| `rasid-<tag>-linux-x86_64-daemon.tar.gz` | `tar czf … -C target/release rasid-daemon -C packaging rasid.service` |
| `rasid-<tag>-linux-x86_64-gnome-extension.zip` | zip of `packaging/rasid@saqr` |
| `rasid-<tag>-linux-x86_64-icons.tar.gz` | `tar czf … -C packaging icons com.saqr.rasid.desktop` |

### Install (user-level, no root)

The supported path is `./scripts/install.sh`; for an existing checkout,
`./scripts/update.sh` pulls, reinstalls, and restarts `rasid.service`. Manual
steps remain:

1. Copy binaries:
   ```sh
   cp target/release/rasid-rune target/release/rasid-daemon ~/.local/bin/
   ```
2. Desktop entry and icons (from `packaging/`):
   ```sh
   mkdir -p ~/.local/share/applications ~/.local/share/icons/hicolor
   cp packaging/com.saqr.rasid.desktop ~/.local/share/applications/
   cp -r packaging/icons/hicolor/* ~/.local/share/icons/hicolor/
   ```
   The entry runs `rasid-rune` from `PATH` and uses the `com.saqr.rasid` icon.
3. Tracker service (systemd user unit, start the daemon at login):
   ```sh
   cp packaging/rasid.service ~/.config/systemd/user/
   systemctl --user daemon-reload && systemctl --user enable --now rasid.service
   ```
   The service runs `%h/.local/bin/rasid-daemon` on the bus name
   `com.saqr.rasid` (the frontend probes both `com.saqr.rasid.Daemon` and
   `com.saqr.rasid`).
4. GNOME Shell extension `rasid@saqr` must be installed for window tracking:
   `~/.local/share/gnome-shell/extensions/rasid@saqr/` (enable via
   `gnome-extensions enable rasid@saqr`).

Data: `~/.local/share/rasid/activity.db`.

### Rune frontend tests and snapshots

```sh
cargo test -p rasid-rune
cargo run -p rasid-rune -- --snap /tmp/rasid-overview.png --scene overview --size 1400x900
```

See `rasid-rune/README.md` for scenes, headless scripts and desktop integration.

## Windows

### Build

Prerequisites: Rust 1.99.1 via rustup and the MSVC C++ build tools (Visual Studio
Build Tools with the Desktop development with C++ workload). No Linux packages
or separate daemon are needed.

```powershell
cargo build --release -p rasid-rune
```

Output:
- `target\release\rasid-rune.exe` — native Rune desktop frontend with the
  tracker running in-process and a tray icon

Release asset: `rasid-<tag>-windows-x86_64.exe` (unsigned; users may need to
allow it in SmartScreen).

At runtime the target machine needs the Microsoft Visual C++ Redistributable
for the MSVC toolchain. There is no Windows installer or background service:
launch the exe directly, enable **Launch at login** in Settings for autostart,
and close the window to keep tracking from the tray. Data lives at
`%LOCALAPPDATA%\rasid\activity.db`.

## macOS

### Build and bundle

Prerequisites: macOS 13+, Rust 1.99.1 via rustup, and Xcode Command Line Tools.
Install the Rune bundler from the pinned revision:

```bash
cargo install --git https://github.com/anomalyco/rune --rev fe9b5cfd5409a32d66958d3ecad4645197ae2c75 rune-cli
```

Build and bundle locally (ad-hoc signed `.app`):

```bash
rune bundle -p rasid-rune --bin rasid-rune --name راصد --id com.saqr.rasid \
  --version 1.0.0 --icon rasid-rune/assets/icon.png --min-macos 13.0 \
  --usage NSAppleEventsUsageDescription="Rasid reads the current track name from Music and Spotify." \
  --format app --sign-identity - --out-dir target/bundle
```

Output: `target/bundle/راصد.app` (or `.app.zip`/`.dmg` with `--format`).
Suggested release asset: `rasid-<tag>-macos-<arch>.zip` or `.dmg` for the architecture you build on.
For public distribution, replace `--sign-identity -` with a Developer ID
Application certificate and notarize with `--notarize` (requires an Apple
Developer account; outside the local build scope).

### Runtime notes

- The app runs the tracker in-process; there is no background service, installer,
  or D-Bus. Closing the window hides Rasid in the menu bar; quit from the menu.
- Notifications and **Launch at login** (`SMAppService`, macOS 13+) require
  launching the bundled `.app` with bundle id `com.saqr.rasid`; `cargo run` from
  `target/debug` cannot post notifications or register a login item.
- Window titles require Accessibility permission (System Settings → Privacy &
  Security → Accessibility); without it the app is still tracked with an empty
  title. Music/Spotify playback requires Automation permission on first poll;
  other media players rely on their window titles.
- Data lives at `~/Library/Application Support/rasid/activity.db`.
