#!/usr/bin/env bash
# Fetch the pinned waytime checkout beside this repository.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
TARGET="${1:-$REPO_ROOT/../waytime-cli}"
REF="$(tr -d '[:space:]' < "$REPO_ROOT/packaging/waytime.ref")"
WAYTIME_REPO="https://github.com/Can3299/waytime-cli.git"

if [[ -e "$TARGET" && ! -d "$TARGET/.git" ]]; then
  echo "error: $TARGET exists but is not a git checkout" >&2
  exit 1
fi

if [[ ! -d "$TARGET/.git" ]]; then
  git clone "$WAYTIME_REPO" "$TARGET"
fi

git -C "$TARGET" fetch origin "$REF"
git -C "$TARGET" checkout --detach "$REF"
echo "waytime checkout ready at $TARGET ($REF)"
