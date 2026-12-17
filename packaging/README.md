# Packaging

Packaging recipes for **waytime-gui**. The application embeds its SVG icons
and uses the `waytime` crate from a sibling checkout (`../waytime-cli`), so
source builds need both repositories available.

`waytime` itself is not available in the Arch Linux or Debian repositories;
install the daemon and create its database separately from
<https://github.com/nxoji/waytime>. `waytime-gui` only reads
`~/.local/share/waytime/data.db` and `~/.config/waytime/config.toml`.

## Arch Linux — build from source (`arch/PKGBUILD`)

```bash
cd packaging/arch
makepkg -si
```

The PKGBUILD downloads the `waytime-gui` tag and the matching `waytime` tag
(`_waytime_ver=0.3.0`). Its `prepare()` step exposes that checkout as
`../waytime-cli` so the Cargo path dependency resolves.

Run `updpkgsums` in `packaging/arch` once the release tags are published to
replace the placeholder `SKIP` checksums.

## Arch Linux — prebuilt binary (`arch-bin/PKGBUILD`)

```bash
cd packaging/arch-bin
makepkg -si
```

This builds the `waytime-gui-bin` package (it provides and conflicts with
`waytime-gui`). It expects a GitHub release for tag `v0.1.0` containing
`waytime-gui-v0.1.0-linux-x86_64.tar.gz`, with the `waytime-gui` binary at
the archive root (directory `waytime-gui-v0.1.0-linux-x86_64/`). The desktop
file, icon and license are fetched from the same tag so the archive only has
to carry the binary. Replace the `SKIP` checksums with `updpkgsums` after the
first release is published.

## Debian / Ubuntu (`debian/` + `build-deb.sh`)

Install the build dependencies (from `debian/control`), for example on
Debian/Ubuntu:

```bash
sudo apt install debhelper dpkg-dev cargo rustc pkg-config \
  libfontconfig1-dev libfreetype-dev libxcb1-dev \
  libxkbcommon-dev libxkbcommon-x11-dev
```

Keep a `waytime-cli` checkout (tag `v0.3.0`) next to this repository, or set
`WAYTIME_CLI_DIR`, then run from the repository root:

```bash
./packaging/build-deb.sh
sudo apt install ./waytime-gui_0.1.0-1_amd64.deb
```

The helper stages the GUI sources with `packaging/debian` as `debian/` and
links the sibling `waytime-cli` checkout beside them before running
`dpkg-buildpackage -b -us -uc`. The resulting `.deb` is copied to the current
directory (override with `OUT_DIR=...`). Extra arguments are passed through
to `dpkg-buildpackage` (for example `-d` to skip build-dependency checks;
set `DEB_BUILD_OPTIONS=nocheck` to skip the test run). `debian/README.source`
describes the equivalent manual layout.

The package installs the binary, desktop entry and hicolor icon. It
recommends `xdg-utils` for opening `config.toml` in the default editor. The
`waytime` daemon is not packaged; see `debian/README.Debian`.

## GitHub Releases workflow

`.github/workflows/release.yml` runs whenever a release is published. The
release tag must use the `v<version>` form (for example `v0.1.0`) and match the
version in `Cargo.toml` and the packaging recipes; `WAYTIME_VERSION` in the
workflow must match the `waytime` tag used by the Arch PKGBUILD. It builds and
attaches:

- `waytime-gui-v<tag>-linux-x86_64.tar.gz` (prebuilt binary archive)
- `waytime-gui_<version>-1_amd64.deb` (Debian package)
- `waytime-gui-<version>-1-x86_64.pkg.tar.zst` (Arch source package)
- `waytime-gui-bin-<version>-1-x86_64.pkg.tar.zst` (Arch binary package)

The binary archive is uploaded first so the `arch-bin` PKGBUILD can download
it while building; the remaining packages are uploaded in a final job. The
Debian build uses a stable Rust toolchain from `rustup` and passes `-d` to
`dpkg-buildpackage`, since the runner's distro Rust is too old for edition
2024.

## Version bump checklist

1. Update `version` in `Cargo.toml` (and `waytime` tag if the sibling version
   changes, including `WAYTIME_VERSION` in `.github/workflows/release.yml`).
2. Update `pkgver`, `_waytime_ver` and checksums in `packaging/arch/PKGBUILD`.
3. Update `pkgver` and checksums in `packaging/arch-bin/PKGBUILD`.
4. Add a new entry to `packaging/debian/changelog`.
5. Confirm the release archive name/directory matches the `arch-bin` PKGBUILD.
