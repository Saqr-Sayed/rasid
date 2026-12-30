#!/usr/bin/env bash
set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "usage: $0 <release-tag>" >&2
  exit 2
fi

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CARGO_TOML="$ROOT/rasid-rune/Cargo.toml"
version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$CARGO_TOML" | head -n 1)"
if [[ -z "$version" ]]; then
  echo "could not read package version from $CARGO_TOML" >&2
  exit 2
fi

normalize() {
  local value="$1"
  value="${value#[vV]}"
  if [[ ! "$value" =~ ^[0-9]+(\.[0-9]+)*$ ]]; then
    return 1
  fi
  local IFS=.
  local -a parts=()
  read -r -a parts <<< "$value"
  while (( ${#parts[@]} < 3 )); do
    parts+=("0")
  done
  local out="" part
  for part in "${parts[@]}"; do
    if [[ -n "$out" ]]; then
      out+="."
    fi
    out+="$((10#$part))"
  done
  printf '%s\n' "$out"
}

if ! tag_version="$(normalize "$1")"; then
  echo "invalid release tag: $1" >&2
  exit 2
fi
if ! cargo_version="$(normalize "$version")"; then
  echo "invalid Cargo package version: $version" >&2
  exit 2
fi

if [[ "$tag_version" != "$cargo_version" ]]; then
  echo "release tag $1 (normalized $tag_version) does not match rasid-rune/Cargo.toml version $version (normalized $cargo_version)" >&2
  exit 1
fi
