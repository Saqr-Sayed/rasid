#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
BIN_DIR="${HOME}/.local/bin"
SYSTEMD_DIR="${HOME}/.config/systemd/user"
APPS_DIR="${HOME}/.local/share/applications"
ICONS_DIR="${HOME}/.local/share/icons/hicolor"
EXT_DIR="${HOME}/.local/share/gnome-shell/extensions"
KWIN_DIR="${HOME}/.local/share/kwin/scripts/kwin-rasid"

cd "$ROOT"
cargo build --release -p rasid-rune -p rasid-daemon

mkdir -p "$BIN_DIR" "$SYSTEMD_DIR" "$APPS_DIR" "$ICONS_DIR" "$EXT_DIR"
install -m755 "$TARGET_DIR/release/rasid-rune" "$BIN_DIR/rasid-rune"
install -m755 "$TARGET_DIR/release/rasid-daemon" "$BIN_DIR/rasid-daemon"
install -m644 packaging/rasid.service "$SYSTEMD_DIR/rasid.service"
install -m644 packaging/com.saqr.rasid.desktop "$APPS_DIR/com.saqr.rasid.desktop"
cp -r packaging/icons/hicolor/* "$ICONS_DIR/"
if [[ ! -f "$ICONS_DIR/index.theme" && -f /usr/share/icons/hicolor/index.theme ]]; then
    install -m644 /usr/share/icons/hicolor/index.theme "$ICONS_DIR/index.theme"
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$ICONS_DIR" >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APPS_DIR" >/dev/null 2>&1 || true
fi
rm -rf "$EXT_DIR/rasid@saqr"
cp -r packaging/rasid@saqr "$EXT_DIR/"

# KDE/Plasma: install and enable the KWin script. Only on KDE sessions: the
# daemon treats the script directory's presence as a KDE hint.
DE_HINT="$(printf '%s %s' "${XDG_CURRENT_DESKTOP:-}" "${DESKTOP_SESSION:-}" | tr '[:upper:]' '[:lower:]')"
if [[ "$DE_HINT" == *kde* || "$DE_HINT" == *plasma* ]]; then
    mkdir -p "$(dirname "$KWIN_DIR")"
    rm -rf "$KWIN_DIR"
    cp -r packaging/kwin-rasid "$KWIN_DIR"
    if command -v kwriteconfig6 >/dev/null 2>&1; then
        kwriteconfig6 --file kwinrc --group Plugins --key kwin-rasidEnabled true || true
    elif command -v kwriteconfig5 >/dev/null 2>&1; then
        kwriteconfig5 --file kwinrc --group Plugins --key kwin-rasidEnabled true || true
    fi
    if command -v qdbus6 >/dev/null 2>&1; then
        qdbus6 org.kde.KWin /KWin reconfigure >/dev/null 2>&1 || true
    elif command -v qdbus >/dev/null 2>&1; then
        qdbus org.kde.KWin /KWin reconfigure >/dev/null 2>&1 || true
    fi
fi

# Autostart via XDG .desktop entry; works on every Linux desktop.
"$BIN_DIR/rasid-daemon" --install

# Keep the legacy systemd unit as a fallback only. Disable it so a login does
# not start a second daemon alongside the autostart entry.
if command -v systemctl >/dev/null 2>&1; then
    systemctl --user daemon-reload || true
    systemctl --user disable --now rasid.service >/dev/null 2>&1 || true
fi

if command -v gnome-extensions >/dev/null 2>&1; then
    gnome-extensions enable rasid@saqr || true
fi

nohup "$BIN_DIR/rasid-daemon" >/dev/null 2>&1 &
echo "Rasid installed. Launch it from the app grid or run: rasid-rune"
