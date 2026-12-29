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
