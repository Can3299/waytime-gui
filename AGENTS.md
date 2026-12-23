# waytime-gui — agent notes

Read-only GPUI viewer for the `waytime` usage tracker. Tracking, SQLite
storage, and config live in the `waytime` fork checked out as the sibling
`../waytime-cli/` (separate git repo, versioned path dependency in
`Cargo.toml`); this crate must be able to build against the exact commit
pinned in `packaging/waytime.ref`. `scripts/fetch-waytime.sh`, CI and release
jobs all fetch that commit from `https://github.com/Can3299/waytime-cli`; the
fork carries the library and bucketed-summary API used by the GUI.

## Commands

- `cargo test` — headless test suite; focus with e.g. `cargo test bucket_edges`
  or `cargo test load_from_db`.
- `cargo clippy --all-targets`
- `cargo fmt` (verify with `cargo fmt --check`)
- `cargo build --release --locked && ./target/release/waytime-gui` — launching
  needs a Wayland/X11 graphical session; do not expect the binary to run
  headless.
- `./packaging/check-versions.sh [v<version>]` — checks version metadata and
  that `../waytime-cli` is at the pinned waytime commit.
- `desktop-file-validate assets/waytime-gui.desktop`
- `./scripts/generate-third-party-notices.py` — regenerate
  `THIRD_PARTY_NOTICES.md` after dependency changes.

## Architecture boundaries

- `src/main.rs` only opens the window; `src/view.rs` (`WaytimeView`) owns UI
  state and spawns loads.
- `src/data.rs` is the **only** module that talks to `waytime` storage/config,
  and is GPUI-free. Keep new data logic there so it stays testable via
  `load_from_db(path, config, warning, period)` against a temp DB —
  `data::load` resolves the user's real database path.
- Views render one immutable `PeriodData` snapshot (`src/model.rs`) so chart
  and list never diverge. All DB/file IO runs on GPUI's background executor
  (`data::load`); `render` must not query SQLite. `request_id` in `view.rs`
  drops stale loads — preserve that pattern for async loads.
- Reuse the sibling instead of duplicating: `ReportPeriod` /
  `get_range_for_period`, `Config::{get_category, get_limit_seconds}`,
  `format_duration` / `format_compact_duration` from `waytime::cli`, and the
  summary SQL semantics. The one intentional exception is SQLite access:
  `waytime::db::Database::open()` creates directories, enables WAL and runs
  migrations, so `data.rs` owns its `UsageDb` read-only facade with the same
  clamping queries. Keep that SQL identical to the waytime crate.

## Invariants and gotchas

- Read-only: never write/migrate the database or config from this crate.
  Open an existing DB with `SQLITE_OPEN_READ_ONLY`; never call
  `Database::open`/`open_at` outside tests. Missing DB/config must stay
  missing. A malformed `config.toml` is non-fatal — `data::load` falls back to
  `Config::default()` and attaches a warning to the snapshot.
- Do not bump/remove the `libc = "=0.2.183"` pin in `Cargo.toml` casually:
  gpui 0.2.2's transitive `xattr 0.2.3` needs `libc::ENOATTR`, removed in
  later libc, and the pin also satisfies mio's floor via waytime-cli's tokio.
- `bucket_edges` (`src/data.rs`) tiles by calendar dates so DST transitions
  are correct; do not replace it with fixed 3600/86400-second steps. Hourly
  buckets for Today/Yesterday, daily for Week/Month.
- Chart shows the top 10 apps (`TOP_APP_LIMIT`) in stable per-app colors;
  the rest collapse into "Other". Colors hash the lowercased `app_id`
  (FNV-1a, `src/app_color.rs`), never rank — don't key color by position.
- Period definitions must stay identical to the CLI: always go through
  `waytime::cli::get_range_for_period`, don't redefine ranges locally.
- Polling refreshes live periods every 30 s; Yesterday refreshes once after
  midnight and previously-live custom ranges get one final post-midnight
  refresh (`Selection::needs_refresh`). Daily limits are shown only for daily
  scopes (`PeriodData::shows_daily_limits`), not hourly buckets or multi-day
  totals.
- No codegen, migrations, or build script. `assets/*.desktop` / `*.svg` are
  installed manually (see README); the `.desktop` file expects `waytime-gui`
  on `PATH`.
- GPUI 0.2.2 APIs differ from newer releases; follow existing patterns
  (`cx.spawn` / `background_executor`, `weak_entity` click handlers,
  `uniform_list`) rather than assuming current GPUI docs apply.

## Testing

- Tests must never touch the real database at
  `~/.local/share/waytime/data.db`: use `Database::open_at(temp_path)` only
  to seed a temp DB, then `load_from_db(&path, ...)`, as in `src/data.rs`
  tests.
