# Contributing

Thanks for your interest in Rasid. This is a small, focused project — please
open an issue or start a discussion before sending a pull request for a new
feature, so we agree on the direction first. Bugs and small fixes are welcome
directly.

## Project layout

- `rasid-core/` — shared tracking logic + SQLite database
- `rasid-daemon/` — Linux D-Bus service with GNOME, KDE, Hyprland, Sway, X11, and idle backends
- `rasid-rune/` — native Rune desktop frontend (Rasid Nocturne identity; Windows/macOS in-process tracker, Linux daemon client)
- `packaging/` — desktop entry, icons, systemd unit, GNOME extension, and KDE KWin script

## Setup

```sh
rustup toolchain install 1.99.1   # pinned in rust-toolchain.toml
cargo build -p rasid-rune -p rasid-daemon
cargo run -p rasid-rune
```

No Node.js or GTK/WebKit development packages are needed.

## Testing

```sh
cargo clippy --workspace --all-targets
cargo test --workspace --no-fail-fast
```

GitHub Actions runs the same clippy and test suite on Linux, Windows, and macOS (see
`.github/workflows/ci.yml`).

### Accessibility smoke check

With GNOME 51 and Orca available, enable accessibility, launch `rasid-rune`, and
run the AT-SPI check:

```sh
gsettings set org.gnome.desktop.interface toolkit-accessibility true
gsettings set org.gnome.desktop.a11y.applications screen-reader-enabled true
rasid-rune &
python3 scripts/atspi-smoke.py
```

It verifies the RTL accessible names, `keyshortcuts`/Action bindings for
`Ctrl+1..4`, `Ctrl+,` and `F`, and that every interactive control in all five
views has a non-empty accessible name. Restore your accessibility settings
afterward if you do not use Orca.

Headless snapshots for visual checks:

```sh
cargo run -p rasid-rune -- --snap /tmp/rasid-overview.png --scene overview --size 1400x900
```

## Pull requests

- Keep changes small and focused; one feature per PR.
- Run `cargo fmt` and `cargo clippy` on your changes.
- Update `docs/RELEASE.md` and the README if the build/install changes.

## Releases

Releases are tagged `v1`, `v2`, … (package versions keep semver). Build the
Rune and daemon release binaries and package them as described in
`docs/RELEASE.md`.
