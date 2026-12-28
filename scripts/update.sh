#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

git pull --ff-only
./scripts/install.sh
systemctl --user restart rasid.service
echo "Rasid updated from $(git rev-parse --short HEAD). Restart the UI to use it."
