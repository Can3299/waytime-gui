# waytime-gui

GPUI desktop interface for [waytime](../waytime-cli/), the Wayland/KDE
application-usage tracker. It is a read-only viewer: all tracking, storage
(SQLite) and configuration stay in the `waytime` crate next door, and this
crate reuses its database queries, time-range logic and duration formatting
through a path dependency. The waytime daemon keeps running independently —
this app only ever reads its database.

## Features

- **Usage chart (top-center):** stacked timeline for the selected period —
  hourly columns for Today/Yesterday and single picked days, daily for
  Week/Month and picked ranges. The 10 most-used
  applications of the period appear in stable per-app colors; everything else
  is aggregated as "Other". The Today chart always shows all 24 hours, with
  hours that have not happened yet faded out.
- **App list (bottom):** applications used during the most recent interval on
  the chart (the current hour today, today for Week/Month), with duration,
  share, configured category, and daily-limit progress. Clicking any chart
  column switches the list to that interval; a toggle shows the whole period.
- **Periods:** Today / Yesterday / Week / Month — the same ranges as the CLI
  (`waytime -w`, `-m`, …), kept in sync by rendering both panels from one
  data snapshot.
- **Custom dates:** the calendar button right of Month opens a date
  picker — double-click one day to view it (hourly, like Yesterday), or
  click two dates to view the range between them (daily buckets, up to
  366 days). Hover previews the range; Escape or clicking outside
  dismisses. Ranges including today keep refreshing live.
- **System theme:** follows the light/dark appearance reported by the
  desktop (xdg-desktop-portal on Linux) and re-themes live.
- **Live updates:** refreshes every 30 s (the daemon's heartbeat cadence),
  plus a manual Refresh button.

## Build & run

Requires a Rust toolchain (edition 2024) and, on Linux, the usual GPUI
runtime libraries (fontconfig, freetype, Vulkan, Wayland/X11 client libs,
xkbcommon). Build from this directory:

```bash
cargo build --release
./target/release/waytime-gui
```

The sibling `../waytime-cli/` checkout must be present (path dependency).
Data comes from the daemon's database at
`~/.local/share/waytime/data.db`; categories/limits are read from
`~/.config/waytime/config.toml` if present.

Optional desktop integration: install `assets/waytime-gui.desktop` and
`assets/waytime-gui.svg` into `~/.local/share/applications/` and
`~/.local/share/icons/hicolor/scalable/apps/` respectively.

## Development

```bash
cargo test            # adapter/bucket/color unit tests (temp-DB integration included)
cargo clippy --all-targets
cargo fmt
```

Note: the UI needs a graphical session (Wayland or X11) to launch; the test
suite above runs headless.
