#!/usr/bin/env bash
set -euo pipefail

TAG="${1:-v2}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

[ -f packaging/flatpak/cargo-sources.json ] || {
  echo "missing packaging/flatpak/cargo-sources.json" >&2
  exit 1
}

BUILD_DIR="target/flatpak-build"
REPO_DIR="target/flatpak-repo"
rm -rf "$BUILD_DIR" "$REPO_DIR"

flatpak-builder --force-clean --disable-rofiles-fuse --repo="$REPO_DIR" \
  "$BUILD_DIR" packaging/flatpak/com.saqr.rasid.yml

mkdir -p dist
OUT="dist/rasid-${TAG}-linux-x86_64.flatpak"
flatpak build-bundle "$REPO_DIR" "$OUT" com.saqr.rasid
ls -lh "$OUT"
