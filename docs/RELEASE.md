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
| `rasid-<tag>-linux-x86_64.tar.gz` | single archive with `rasid-rune` and `rasid-daemon`, `com.saqr.rasid.desktop`, `icons/`, and `rasid.service` |
| `rasid-<tag>-linux-x86_64.AppImage` | portable single-file AppDir with `rasid-rune` and `rasid-daemon` |
| `rasid-<tag>-linux-x86_64.flatpak` | single-file Flatpak bundle for `com.saqr.rasid` |

The Linux archive contains `rasid-rune`, `rasid-daemon`, `com.saqr.rasid.desktop`,
`icons/`, and `rasid.service`. Extract it, keep `rasid-rune` and `rasid-daemon`
together in the same directory, and launch `./rasid-rune`; the app installs the
bundled GNOME extension or KDE KWin script, starts the daemon, and registers XDG
autostart on first launch.

The **AppImage** is a single portable executable:

```sh
chmod +x rasid-v2-linux-x86_64.AppImage
./rasid-v2-linux-x86_64.AppImage
```

On launch its `AppRun` copies the bundled `rasid-daemon` to
`~/.local/share/rasid/bin/rasid-daemon` and exports `RASID_DAEMON_BIN` so the
daemon, autostart entry, and D-Bus service survive after the AppImage exits.
AppImage is not sandboxed, so it uses the normal host data path
`~/.local/share/rasid/activity.db` and the same desktop self-setup as the tar
archive.

The **Flatpak** bundle installs per user and runs sandboxed:

```sh
flatpak install --user ./rasid-v2-linux-x86_64.flatpak
flatpak run com.saqr.rasid
```

Flatpak data lives at
`~/.var/app/com.saqr.rasid/data/rasid/activity.db`. The manifest grants
`--filesystem=home` so the app can still install the host GNOME extension/KDE
KWin script and XDG autostart entry; the daemon autostart entry runs
`flatpak run --command=rasid-daemon com.saqr.rasid`, and Flatpak skips the host
systemd user unit. On GNOME, log out and back in once to activate the extension
(you will be notified on first launch). Desktop portals and sandbox rules may
limit window tracking on Hyprland/Sway; X11 and GNOME/KDE backends are the
supported Flatpak targets.

Flatpak builds are updated by Flatpak rather than the in-app updater: **Check
now** still reports a newer release, but installation goes through
`flatpak update --user com.saqr.rasid` (or your software center). Like the
other Linux/Windows/macOS downloads, release assets are fetched over HTTPS from
GitHub and verified against the release's `SHA256SUMS` asset before installation;
releases are still unsigned (see `rasid-rune/src/updater.rs`).

### Build AppImage and Flatpak locally

AppImage (uses `target/release` binaries, downloads pinned appimagetool 1.9.1):

```sh
./scripts/package-appimage.sh v2
# or reuse an existing release build:
SKIP_BUILD=1 ./scripts/package-appimage.sh v2
```

Flatpak (needs `flatpak` and `flatpak-builder`, the
`org.freedesktop.Platform//25.08`, `org.freedesktop.Sdk//25.08`, and
`org.freedesktop.Sdk.Extension.rust-stable//25.08` runtimes from Flathub; the
offline crate and git sources are in `packaging/flatpak/cargo-sources.json`):

```sh
./scripts/package-flatpak.sh v2
```

Both scripts write their output to `dist/`.

## Automated releases (GitHub Actions)

The `Release` workflow (`.github/workflows/release.yml`) builds and publishes
release assets on GitHub-hosted runners: Linux (`ubuntu-latest`, including the
AppImage and Flatpak bundle), Windows (`windows-latest`), and macOS
(`macos-15-intel`, x86_64). It uploads the unified Linux archive and the
AppImage/Flatpak files listed in the table above,
`rasid-<tag>-windows-x86_64.exe`, and an unsigned
`rasid-<tag>-macos-<arch>.zip` app bundle. The GNOME extension and KDE KWin
script are embedded in `rasid-rune`, so no separate extension archive is needed.

Before tagging a release, bump `[package] version` in `rasid-rune/Cargo.toml` so
its normalized version matches the tag (for example `v3` matches `3.0.0`). The
workflow rejects mismatched tags. When the user presses **Check now** in
Settings → General, installed apps query the latest GitHub release and offer a
self-update from the sidebar using the matching platform asset; there are no
automatic background checks. Existing installs that predate the in-app updater
need one manual update first.

Publish a release by pushing a version tag, for example:

```sh
git tag v2
git push origin v2
```

You can also run the **Release** workflow manually from the Actions tab with an
existing tag. Release notes come from `docs/release-notes/<tag>.md` (for example
`docs/release-notes/v2.md`) via `--notes-file` when creating or updating a
release; the workflow does not use auto-generated contributor lists. Updating an
existing release refreshes its title and notes, removes legacy split Linux
assets, and uploads the current assets.

### Install (user-level, no root)

The supported path is `./scripts/install.sh` (all Linux desktops; it also
installs KDE's KWin script on KDE/Plasma sessions and the GNOME extension files);
for an existing checkout, `./scripts/update.sh` pulls, reinstalls, and restarts
the daemon. Manual steps remain:

On Linux, the Rune app also performs this setup automatically on first launch:
it installs and enables the bundled GNOME extension or KDE KWin script, starts
`rasid-daemon`, registers the XDG autostart entry, and on GNOME posts a
notification asking the user to log out and back in to activate the extension.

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
3. Autostart via XDG entry (primary, all desktops):
   ```sh
   ~/.local/bin/rasid-daemon --install
   ```
   This writes `~/.config/autostart/rasid.desktop` with the absolute daemon
   path; `--uninstall` removes it. The systemd user unit in
   `packaging/rasid.service` (`After=default.target`, `WantedBy=default.target`)
   is an optional fallback for systems without XDG autostart; do not enable
   both. The daemon serves `com.saqr.rasid.Daemon` and `com.saqr.rasid` (the
   frontend probes both) and receives KDE active-window pushes on
   `com.saqr.rasid.Daemon` at `/com/saqr/rasid/WindowSource`.
4. Window tracking backend by desktop (manual fallback; the app does this automatically on first launch):
   - GNOME: install `~/.local/share/gnome-shell/extensions/rasid@saqr/` from
     `packaging/rasid@saqr` and run `gnome-extensions enable rasid@saqr`.
   - KDE Plasma: install `packaging/kwin-rasid` to
     `~/.local/share/kwin/scripts/kwin-rasid` and enable `kwin-rasid` in KWin
     Scripts (the install script enables it with `kwriteconfig6`).
   - Hyprland and Sway use their native sockets; XFCE, Cinnamon, MATE, and
     Plasma/X11 use X11 `_NET_ACTIVE_WINDOW`; COSMIC falls back to X11 when
     XWayland is available, otherwise idle.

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
  --version 2.0.0 --icon rasid-rune/assets/icon.png --min-macos 13.0 \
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
