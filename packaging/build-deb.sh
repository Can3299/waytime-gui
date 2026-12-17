#!/usr/bin/env bash
# Build a binary Debian package without placing debian/ at the repo root.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
WAYTIME_CLI_DIR="$(cd "${WAYTIME_CLI_DIR:-$REPO_ROOT/../waytime-cli}" 2>/dev/null && pwd || true)"

if [[ -z "$WAYTIME_CLI_DIR" || ! -f "$WAYTIME_CLI_DIR/Cargo.toml" ]]; then
  echo "error: waytime-cli checkout not found; set WAYTIME_CLI_DIR to its path" >&2
  exit 1
fi

STAGE="$(mktemp -d "${TMPDIR:-/tmp}/waytime-gui-deb.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT

mkdir -p "$STAGE/waytime-gui"
cp -a "$REPO_ROOT/Cargo.toml" "$REPO_ROOT/Cargo.lock" "$REPO_ROOT/LICENSE" \
  "$REPO_ROOT/README.md" "$REPO_ROOT/src" "$REPO_ROOT/assets" "$STAGE/waytime-gui/"
cp -a "$SCRIPT_DIR/debian" "$STAGE/waytime-gui/debian"
ln -s "$WAYTIME_CLI_DIR" "$STAGE/waytime-cli"

(
  cd "$STAGE/waytime-gui"
  dpkg-buildpackage -b -us -uc "$@"
)

OUT_DIR="${OUT_DIR:-$PWD}"
mkdir -p "$OUT_DIR"
cp "$STAGE"/waytime-gui_*.deb "$OUT_DIR"/
echo "Debian package written to $OUT_DIR/"
