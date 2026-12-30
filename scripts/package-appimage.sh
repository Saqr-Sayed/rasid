#!/usr/bin/env bash
set -euo pipefail

TAG="${1:-v2}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

ARCH="${ARCH:-x86_64}"
case "$ARCH" in
  x86_64|aarch64) ;;
  *) echo "unsupported ARCH: $ARCH" >&2; exit 1 ;;
esac

if [ "${SKIP_BUILD:-0}" != "1" ]; then
  cargo build --release -p rasid-rune -p rasid-daemon
fi

BIN_RUNE="target/release/rasid-rune"
BIN_DAEMON="target/release/rasid-daemon"
[ -x "$BIN_RUNE" ] || { echo "missing $BIN_RUNE" >&2; exit 1; }
[ -x "$BIN_DAEMON" ] || { echo "missing $BIN_DAEMON" >&2; exit 1; }

TOOL_VERSION="1.9.1"
TOOL_DIR="target/appimagetool"
TOOL="$TOOL_DIR/appimagetool-${ARCH}.AppImage"
if [ ! -x "$TOOL" ]; then
  mkdir -p "$TOOL_DIR"
  curl -fSL --retry 3 --max-time 180 -o "$TOOL" \
    "https://github.com/AppImage/appimagetool/releases/download/${TOOL_VERSION}/appimagetool-${ARCH}.AppImage"
  chmod +x "$TOOL"
fi

APPDIR="target/AppDir"
rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications" \
  "$APPDIR/usr/share/metainfo" "$APPDIR/usr/share/icons/hicolor"
cp "$BIN_RUNE" "$APPDIR/usr/bin/rasid-rune"
cp "$BIN_DAEMON" "$APPDIR/usr/bin/rasid-daemon"
cp packaging/com.saqr.rasid.desktop "$APPDIR/com.saqr.rasid.desktop"
cp packaging/com.saqr.rasid.desktop "$APPDIR/usr/share/applications/com.saqr.rasid.desktop"
cp packaging/com.saqr.rasid.metainfo.xml "$APPDIR/usr/share/metainfo/com.saqr.rasid.metainfo.xml"
cp -r packaging/icons/hicolor/. "$APPDIR/usr/share/icons/hicolor/"
cp packaging/icons/hicolor/256x256/apps/com.saqr.rasid.png "$APPDIR/com.saqr.rasid.png"

cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
set -eu
APPDIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
DATA_HOME="${XDG_DATA_HOME:-${HOME:-/tmp}/.local/share}"
DAEMON_DIR="$DATA_HOME/rasid/bin"
DAEMON="$DAEMON_DIR/rasid-daemon"
BUNDLED="$APPDIR/usr/bin/rasid-daemon"

if [ -f "$BUNDLED" ]; then
  if ! cmp -s "$BUNDLED" "$DAEMON" 2>/dev/null; then
    mkdir -p "$DAEMON_DIR"
    TMP="$DAEMON.tmp.$$"
    cp "$BUNDLED" "$TMP"
    chmod 755 "$TMP"
    mv -f "$TMP" "$DAEMON"
  fi
  export RASID_DAEMON_BIN="$DAEMON"
fi

exec "$APPDIR/usr/bin/rasid-rune" "$@"
EOF
chmod +x "$APPDIR/AppRun"

mkdir -p dist
OUT="dist/rasid-${TAG}-linux-${ARCH}.AppImage"
rm -f "$OUT"
APPIMAGE_EXTRACT_AND_RUN=1 ARCH="$ARCH" "$TOOL" -n "$APPDIR" "$OUT"
chmod +x "$OUT"
ls -lh "$OUT"
