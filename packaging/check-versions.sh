#!/usr/bin/env bash
# Verify that release metadata and the pinned upstream waytime checkout agree.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
cd "$REPO_ROOT"

fail() {
  echo "check-versions: $*" >&2
  exit 1
}

package_version() {
  awk -F'"' '/^version = / { print $2; exit }' "$1"
}

gui_version="$(package_version Cargo.toml)"
waytime_ref="$(tr -d '[:space:]' < packaging/waytime.ref)"

if [[ -n "${1:-}" && "$1" != "v$gui_version" ]]; then
  fail "release tag '$1' does not match Cargo.toml version v$gui_version"
fi

pkgver="$(sed -n 's/^pkgver=//p' packaging/arch/PKGBUILD)"
pkgver_bin="$(sed -n 's/^pkgver=//p' packaging/arch-bin/PKGBUILD)"
[[ "$pkgver" == "$gui_version" ]] || fail "packaging/arch/PKGBUILD pkgver=$pkgver, expected $gui_version"
[[ "$pkgver_bin" == "$gui_version" ]] || fail "packaging/arch-bin/PKGBUILD pkgver=$pkgver_bin, expected $gui_version"

changelog_version="$(sed -n '1s/^[^(]*(\([^-)]*\)-.*/\1/p' packaging/debian/changelog)"
[[ "$changelog_version" == "$gui_version" ]] || fail "debian/changelog version=$changelog_version, expected $gui_version"

for pkgbuild in packaging/arch/PKGBUILD packaging/arch-bin/PKGBUILD; do
  ref="$(sed -n 's/^_waytime_ref=//p' "$pkgbuild")"
  [[ "$ref" == "$waytime_ref" ]] || fail "$pkgbuild _waytime_ref=$ref, expected $waytime_ref"
done

if [[ -f ../waytime-cli/Cargo.toml ]]; then
  waytime_version="$(package_version ../waytime-cli/Cargo.toml)"
  grep -Eq "^waytime = \{ version = \"$waytime_version\", path = \"\.\./waytime-cli\" \}$" Cargo.toml ||
    fail "Cargo.toml waytime dependency must be version \"$waytime_version\" with path ../waytime-cli"

  if git -C ../waytime-cli rev-parse --git-dir >/dev/null 2>&1; then
    sibling_head="$(git -C ../waytime-cli rev-parse HEAD)"
    [[ "$sibling_head" == "$waytime_ref" ]] ||
      fail "../waytime-cli is at $sibling_head, expected pinned upstream ref $waytime_ref"
  fi
fi

echo "check-versions: OK (waytime-gui $gui_version, waytime ref $waytime_ref)"
