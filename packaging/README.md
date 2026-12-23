# Packaging

Packaging recipes for **waytime-gui**. The application embeds its SVG icons
and uses the `waytime` crate from the `Can3299/waytime-cli` fork checked out as
a sibling checkout (`../waytime-cli`), so source builds need both repositories
available. The exact commit is pinned in `packaging/waytime.ref`; CI and release
jobs fetch that commit from <https://github.com/Can3299/waytime-cli>.

`waytime` itself is not available in the Arch Linux or Debian repositories;
install the daemon and create its database separately from
<https://github.com/Can3299/waytime-cli>. `waytime-gui` opens
`~/.local/share/waytime/data.db` read-only and reads
`~/.config/waytime/config.toml` only if it already exists.

## Runtime requirements

- A Vulkan driver/ICD for rendering (Mesa or the vendor driver).
- Wayland or X11 client libraries and `xkbcommon`.
- `xdg-desktop-portal` for system light/dark theme detection.
- `xdg-utils` (recommended/optional) to open an existing `config.toml` in the
  default editor.

The package recipes install `LICENSE`, `NOTICE` and `THIRD_PARTY_NOTICES.md`.

## Arch Linux — build from source (`arch/PKGBUILD`)

```bash
cd packaging/arch
updpkgsums
makepkg -si
```

The PKGBUILD downloads the `waytime-gui` tag and the pinned `waytime`
commit (`_waytime_ref`, kept in sync with `packaging/waytime.ref`).
Its `prepare()` step exposes that checkout as `../waytime-cli` so the Cargo
path dependency resolves.

The `sha256sums` entries in the repository are placeholders because the source
tag archive cannot contain its own hash. The release workflow runs
`updpkgsums` on the tagged source and publishes the verified
`PKGBUILD-waytime-gui` and `SRCINFO-waytime-gui` as release assets. Use those
files for AUR submissions; do not submit a recipe with `SKIP` checksums.

## Arch Linux — prebuilt binary (`arch-bin/PKGBUILD`)

```bash
cd packaging/arch-bin
updpkgsums
makepkg -si
```

This builds the `waytime-gui-bin` package (it provides and conflicts with
`waytime-gui`). It expects the GitHub release for tag `v0.1.0` containing
`waytime-gui-v0.1.0-linux-x86_64.tar.gz`, with the `waytime-gui` binary at the
archive root (directory `waytime-gui-v0.1.0-linux-x86_64/`). The desktop file,
icon, license and notices are fetched from the same tag.

As with the source recipe, the release workflow computes real checksums and
publishes the verified `PKGBUILD-waytime-gui-bin` and
`SRCINFO-waytime-gui-bin` for AUR use.

## Debian / Ubuntu (`debian/` + `build-deb.sh`)

Install the build dependencies (from `debian/control`), for example on
Debian/Ubuntu:

```bash
sudo apt install debhelper dpkg-dev cargo rustc pkg-config \
  libfontconfig1-dev libfreetype-dev libxcb1-dev \
  libxkbcommon-dev libxkbcommon-x11-dev
```

Fetch the pinned `waytime` fork checkout next to this repository with
`scripts/fetch-waytime.sh` (or set `WAYTIME_CLI_DIR` to a checkout at the
commit in `packaging/waytime.ref`), then run from the repository root:

```bash
./packaging/build-deb.sh
sudo apt install ./waytime-gui_0.1.0-1_amd64.deb
```

The helper stages the GUI sources with `packaging/debian` as `debian/`, links
the sibling `waytime` checkout beside them, verifies that the
checkout is at the pinned commit, and runs
`dpkg-buildpackage -b -us -uc`. The resulting `.deb` is copied to the current
directory (override with `OUT_DIR=...`). Extra arguments are passed through
to `dpkg-buildpackage` (for example `-d` to skip build-dependency checks when
building on a host with an older distro Rust; set
`DEB_BUILD_OPTIONS=nocheck` to skip the test run). `debian/README.source`
describes the equivalent manual layout.

The package installs the binary, desktop entry, hicolor icon, README, NOTICE
and third-party notices. It recommends `xdg-utils`, `xdg-desktop-portal` and
`mesa-vulkan-drivers` (or another Vulkan ICD). The `waytime` daemon is not
packaged; see `debian/README.Debian`.

The generated `.deb` is suitable for GitHub release distribution, not direct
upload to the Debian archive: official Debian builds require source-only
dependencies and a Debian toolchain that supports Rust edition 2024.

## GitHub Releases workflow

`.github/workflows/ci.yml` runs on pushes and pull requests: version and
pinned-waytime checks, `cargo fmt --check`, Clippy with warnings denied,
locked tests, desktop-entry validation, and a third-party-notices freshness
check.

`.github/workflows/release.yml` runs whenever a release is published. The
release tag must use the `v<version>` form (for example `v0.1.0`) and match the
version in `Cargo.toml` and all packaging recipes; `packaging/check-versions.sh`
enforces this before anything is built. Every job checks out the
`Can3299/waytime-cli` fork at `packaging/waytime.ref`. It builds and
attaches:

- `waytime-gui-v<version>-linux-x86_64.tar.gz` (prebuilt binary archive)
- `waytime-gui_<version>-1_amd64.deb` (Debian package)
- `waytime-gui-<version>-1-x86_64.pkg.tar.zst` (Arch source package)
- `waytime-gui-bin-<version>-1-x86_64.pkg.tar.zst` (Arch binary package)
- `PKGBUILD-waytime-gui`, `SRCINFO-waytime-gui` (verified Arch source recipe)
- `PKGBUILD-waytime-gui-bin`, `SRCINFO-waytime-gui-bin` (verified Arch binary recipe)
- `SHA256SUMS` for all uploaded release files

The binary archive is uploaded first so the `arch-bin` PKGBUILD can download
it while building; the remaining packages, finalized recipes and checksums
are uploaded in the final job. The release workflow has read-only default
permissions and grants `contents: write` only to the two upload jobs. Debian
uses a stable Rust toolchain from `rustup` and passes `-d` to
`dpkg-buildpackage`, since the Ubuntu runner's distro Rust is too old for
edition 2024.

The prebuilt binary and `.deb` are built on Ubuntu 22.04 (glibc 2.35) for
wider compatibility; distributions older than that should rebuild from source
or use a newer glibc.

## Version bump checklist

1. Update `version` in `Cargo.toml`.
2. Update `packaging/waytime.ref` if the pinned `waytime` fork commit changes,
   and update the `waytime` version in `Cargo.toml` (then run `cargo update -p
   waytime`).
3. Update `pkgver` and `_waytime_ref` in both PKGBUILDs.
4. Update `packaging/debian/changelog`.
5. Update `README.md` if installation or compatibility details change.
6. Run `./packaging/check-versions.sh v<version>`, `cargo test --locked`, and
   regenerate `THIRD_PARTY_NOTICES.md` if dependencies changed.
7. Confirm the release archive name/directory matches the `arch-bin` PKGBUILD.
