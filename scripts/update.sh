#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

git pull --ff-only
if command -v systemctl >/dev/null 2>&1; then
    systemctl --user stop rasid.service >/dev/null 2>&1 || true
fi
if command -v pkill >/dev/null 2>&1; then
    pkill -x rasid-daemon >/dev/null 2>&1 || true
fi
./scripts/install.sh
echo "Rasid updated from $(git rev-parse --short HEAD). Restart the UI to use it."
