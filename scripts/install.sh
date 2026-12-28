#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
BIN_DIR="${HOME}/.local/bin"
SYSTEMD_DIR="${HOME}/.config/systemd/user"
APPS_DIR="${HOME}/.local/share/applications"
ICONS_DIR="${HOME}/.local/share/icons/hicolor"
EXT_DIR="${HOME}/.local/share/gnome-shell/extensions"

cd "$ROOT"
cargo build --release -p rasid-rune -p rasid-daemon

mkdir -p "$BIN_DIR" "$SYSTEMD_DIR" "$APPS_DIR" "$ICONS_DIR" "$EXT_DIR"
install -m755 "$TARGET_DIR/release/rasid-rune" "$BIN_DIR/rasid-rune"
install -m755 "$TARGET_DIR/release/rasid-daemon" "$BIN_DIR/rasid-daemon"
install -m644 packaging/rasid.service "$SYSTEMD_DIR/rasid.service"
install -m644 packaging/com.saqr.rasid.desktop "$APPS_DIR/com.saqr.rasid.desktop"
cp -r packaging/icons/hicolor/* "$ICONS_DIR/"
rm -rf "$EXT_DIR/rasid@saqr"
cp -r packaging/rasid@saqr "$EXT_DIR/"

systemctl --user daemon-reload
systemctl --user enable --now rasid.service
if command -v gnome-extensions >/dev/null 2>&1; then
    gnome-extensions enable rasid@saqr || true
fi

echo "Rasid installed. Launch it from the app grid or run: rasid-rune"
