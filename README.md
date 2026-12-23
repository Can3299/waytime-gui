# waytime-gui

![waytime-gui screenshot](assets/waytime-gui.png)

GPUI desktop interface for [waytime](https://github.com/Can3299/waytime-cli), a
fork of the Wayland/KDE application-usage tracker. The fork carries the library
and bucketed-summary API this viewer uses.

It is a **read-only viewer**: the daemon owns tracking, storage and
configuration. `waytime-gui` opens `~/.local/share/waytime/data.db` with
SQLite's read-only flag, never creates or migrates the database, and never
creates or modifies `config.toml`. Range handling, database query semantics,
duration formatting and config parsing are reused from the pinned `waytime`
fork crate in [`packaging/waytime.ref`](packaging/waytime.ref).

## Features

- **Usage chart:** stacked timeline for the selected period — hourly columns
  for Today/Yesterday and single picked days, daily for Week/Month and picked
  ranges. The 10 most-used applications of the period appear in stable per-app
  colors; everything else is aggregated as "Other". The Today chart always
  shows all 24 hours, with hours that have not happened yet faded out.
- **App list:** applications used during the selected chart interval or the
  whole period, with duration, share, configured category and daily-limit
  progress. Clicking any chart column switches the list to that interval; a
  toggle shows the whole period. Daily limits are only shown where a daily
  total is meaningful (single days and daily buckets).
- **Periods:** Today / Yesterday / Week / Month — the same ranges as the CLI
  (`waytime -w`, `-m`, …), kept in sync by rendering both panels from one
  data snapshot.
- **Custom dates:** the calendar button right of Month opens a date picker —
  double-click one day to view it (hourly, like Yesterday), or click two dates
  to view the range between them (daily buckets, up to 366 days). Hover
  previews the range; Escape or clicking outside dismisses. Ranges including
  today keep refreshing live.
- **System theme:** follows the light/dark appearance reported by the desktop
  (xdg-desktop-portal on Linux) and re-themes live.
- **Live updates:** refreshes every 30 s for live periods and at midnight for
  date-dependent selections, plus a manual Refresh button.
- **Config access:** the edit button opens an existing `config.toml` in the
  default editor; missing or malformed files are reported in the UI without
  being created or overwritten.

## Installation

### Prebuilt archive

Download `waytime-gui-v<version>-linux-x86_64.tar.gz` from the
[Releases](https://github.com/Can3299/waytime-gui/releases) page. The archive
contains the binary, desktop entry, icon, licenses and README. Install them,
for example:

```bash
tar -xzf waytime-gui-v0.1.0-linux-x86_64.tar.gz
cd waytime-gui-v0.1.0-linux-x86_64
install -Dm755 waytime-gui ~/.local/bin/waytime-gui
install -Dm644 waytime-gui.desktop ~/.local/share/applications/waytime-gui.desktop
install -Dm644 waytime-gui.svg ~/.local/share/icons/hicolor/scalable/apps/waytime-gui.svg
```

Make sure `~/.local/bin` is on `PATH` so the desktop entry's `Exec=waytime-gui`
resolves.

### Debian / Ubuntu

The GitHub release provides a `.deb` built on Ubuntu 22.04 (glibc 2.35); see
[`packaging/README.md`](packaging/README.md) for building it from source
against the pinned `waytime` commit.

### Arch Linux

Arch recipes for a source build (`waytime-gui`) and the prebuilt binary
(`waytime-gui-bin`) are in `packaging/`. The release workflow publishes
finalized recipes with real checksums alongside the packages; see
[`packaging/README.md`](packaging/README.md).

### Build from source

Requirements:

- Rust 1.85 or newer (edition 2024).
- On Linux: fontconfig, freetype, Vulkan loader and a working Vulkan driver,
  Wayland/X11 client libraries, xkbcommon, pkg-config.
- The pinned `waytime` fork checkout at the commit in `packaging/waytime.ref`.

Fetch the pinned `waytime` fork beside this repository, then build:

```bash
./scripts/fetch-waytime.sh
cargo build --release --locked
./target/release/waytime-gui
```

For the daemon itself and how to create its database, follow the
[waytime README](https://github.com/Can3299/waytime-cli). `waytime-gui` reads
`~/.local/share/waytime/data.db` and `~/.config/waytime/config.toml` if
present. If the database is missing, it shows an error with instructions to
start the daemon instead of creating an empty database.

Runtime theme integration uses `xdg-desktop-portal`; opening the config uses
`xdg-open` from `xdg-utils`.

## Development

```bash
cargo test --locked        # unit tests + temp-DB read-only integration tests
cargo clippy --all-targets --locked -- -D warnings
cargo fmt --check
./packaging/check-versions.sh
desktop-file-validate assets/waytime-gui.desktop
./scripts/generate-third-party-notices.py
```

The UI needs a graphical session (Wayland or X11) to launch; the test suite
runs headless. DST bucket tests run a child process with
`TZ=America/New_York` so they are effective on UTC CI as well.

## License

`waytime-gui` is licensed under the Apache License, Version 2.0; see
[`LICENSE`](LICENSE) and [`NOTICE`](NOTICE). Release binaries statically link
the MIT-licensed `waytime` crate and other third-party crates; their notices
are collected in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).
