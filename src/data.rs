//! Data adapter: the only module that talks to `waytime` storage/config.
//!
//! Ranges come from `waytime::cli::get_range_for_period` (identical to the CLI)
//! and category/limit enrichment reuses `waytime::config::Config`. The SQLite
//! connection is opened read-only and never creates, migrates, or writes the
//! database; config loading never creates a file. This module is GPUI-free and
//! unit-testable against a temp database.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, Local, NaiveDate};
use rusqlite::{Connection, OpenFlags, params};

use waytime::cli::{ReportPeriod, date_to_day_bounds, get_range_for_period};
use waytime::config::Config;
use waytime::db::{AppSummary, BucketSummary};

use crate::model::{AppRow, BucketData, Granularity, PeriodData, Selection};

/// How many apps get their own chart color; the rest collapse into "Other".
pub const TOP_APP_LIMIT: usize = 10;

fn granularity_for_period(period: ReportPeriod) -> Granularity {
    match period {
        ReportPeriod::Today | ReportPeriod::Yesterday => Granularity::Hourly,
        ReportPeriod::Week | ReportPeriod::Month => Granularity::Daily,
    }
}

fn local_date(ts: i64) -> NaiveDate {
    DateTime::from_timestamp(ts, 0)
        .map(|dt| dt.with_timezone(&Local).date_naive())
        .unwrap_or_else(|| Local::now().date_naive())
}

/// Boundary timestamps of the chart buckets tiling `[start_ts, end_ts]` exactly.
///
/// Hourly periods break at every local hour boundary; daily periods at every
/// local midnight. Going through calendar dates (instead of fixed 3600/86400 s
/// steps) keeps the tiling correct across DST transitions: a spring-forward
/// hour simply does not appear, a repeated fall-back hour appears twice.
pub fn bucket_edges(granularity: Granularity, start_ts: i64, end_ts: i64) -> Vec<(i64, i64)> {
    if end_ts <= start_ts {
        return Vec::new();
    }

    let mut points: BTreeSet<i64> = BTreeSet::from([start_ts, end_ts]);
    let first_date = local_date(start_ts);
    let last_date = local_date(end_ts);

    let mut date = first_date;
    loop {
        if granularity == Granularity::Hourly {
            for hour in 0..24u32 {
                let naive = date.and_hms_opt(hour, 0, 0).expect("valid hour");
                for candidate in [
                    naive.and_local_timezone(Local).earliest(),
                    naive.and_local_timezone(Local).latest(),
                ]
                .into_iter()
                .flatten()
                {
                    let ts = candidate.timestamp();
                    if ts > start_ts && ts < end_ts {
                        points.insert(ts);
                    }
                }
            }
        } else {
            let (midnight, _) = date_to_day_bounds(date);
            if midnight > start_ts && midnight < end_ts {
                points.insert(midnight);
            }
        }
        if date >= last_date {
            break;
        }
        date = date.succ_opt().expect("date overflow");
    }

    let points: Vec<i64> = points.into_iter().collect();
    points.windows(2).map(|pair| (pair[0], pair[1])).collect()
}

fn fmt_ts(ts: i64, format: &str) -> String {
    DateTime::from_timestamp(ts, 0)
        .map(|dt| dt.with_timezone(&Local).format(format).to_string())
        .unwrap_or_default()
}

fn bucket_label(granularity: Granularity, start_ts: i64) -> String {
    if granularity == Granularity::Hourly {
        fmt_ts(start_ts, "%H:%M")
    } else {
        fmt_ts(start_ts, "%a %d %b")
    }
}

fn bucket_range_label(granularity: Granularity, start_ts: i64, end_ts: i64) -> String {
    if granularity == Granularity::Hourly {
        format!("{}–{}", fmt_ts(start_ts, "%H:%M"), fmt_ts(end_ts, "%H:%M"))
    } else {
        // Daily buckets tile midnight-to-midnight, so a time range would be
        // a meaningless "00:00–00:00"; the date alone identifies the bucket.
        fmt_ts(start_ts, "%a %d %b")
    }
}

/// Full date(s) for the chart header next to the period label, e.g.
/// "2026 Dec 15" for a single-day period or a start–end range otherwise.
/// `end_ts` is only used for multi-day periods: for Yesterday it is the
/// *next* day's midnight, so the start date alone is correct there.
fn period_date_label(granularity: Granularity, start_ts: i64, end_ts: i64) -> String {
    if granularity == Granularity::Hourly {
        fmt_ts(start_ts, "%Y %b %d")
    } else {
        format!(
            "{} – {}",
            fmt_ts(start_ts, "%Y %b %d"),
            fmt_ts(end_ts, "%Y %b %d")
        )
    }
}

fn enrich(summary: &AppSummary, config: &Config) -> AppRow {
    AppRow {
        app_id: summary.app_id.clone(),
        duration_sec: summary.duration_sec,
        category: config.get_category(&summary.app_id).map(str::to_string),
        limit_sec: config.get_limit_seconds(&summary.app_id),
    }
}

/// A [`Selection`] resolved to concrete timestamps and labels. Presets
/// resolve through the sibling's `get_range_for_period` (CLI-identical);
/// custom ranges resolve through `date_to_day_bounds` on their first/last
/// calendar days, so DST is handled by the same calendar logic as presets.
struct ResolvedRange {
    start_ts: i64,
    /// Exclusive end for totals queries. For a range including today this
    /// is `now` — there is no recorded usage in the future yet.
    end_ts: i64,
    /// End for bucket tiling. May extend past `end_ts` (Today's remaining
    /// hours, or today's daily bucket) so the chart always tiles whole
    /// calendar buckets; buckets past `now` come back empty and faded.
    display_end_ts: i64,
    granularity: Granularity,
    label: String,
    date_label: String,
}

fn resolve_selection(selection: Selection, now_ts: i64) -> ResolvedRange {
    match selection {
        Selection::Preset(period) => {
            let (start_ts, end_ts, label) = get_range_for_period(period);
            let granularity = granularity_for_period(period);
            // Display-only extension for Today: tile buckets to the next
            // local midnight so the chart always shows the full 24 hours,
            // with the hours that have not happened yet rendered faded.
            // Totals still query the CLI-identical `(start_ts, end_ts)`.
            let display_end_ts = if period == ReportPeriod::Today {
                let tomorrow = local_date(end_ts).succ_opt().expect("date overflow");
                date_to_day_bounds(tomorrow).0
            } else {
                end_ts
            };
            ResolvedRange {
                start_ts,
                end_ts,
                display_end_ts,
                granularity,
                label: label.to_string(),
                date_label: period_date_label(granularity, start_ts, end_ts),
            }
        }
        Selection::Custom { start, end } => {
            let today = local_date(now_ts);
            let single_day = start == end;
            let granularity = if single_day {
                Granularity::Hourly
            } else {
                Granularity::Daily
            };
            let (start_ts, _) = date_to_day_bounds(start);
            // Exclusive end: midnight after the last day (not the sibling's
            // 23:59:59 inclusive bound), so buckets tile midnight-to-midnight
            // and the chart's last bucket is the picked end day itself.
            let end_exclusive = date_to_day_bounds(end.succ_opt().expect("date overflow")).0;
            let end_ts = if end >= today { now_ts } else { end_exclusive };
            // Labels mirror the CLI's `--date` / `--from … --to …` forms.
            let label = if single_day {
                start.format("%Y-%m-%d").to_string()
            } else {
                format!("{} to {}", start.format("%Y-%m-%d"), end.format("%Y-%m-%d"))
            };
            let date_label = if single_day {
                start.format("%Y %b %d").to_string()
            } else {
                format!("{} – {}", start.format("%Y %b %d"), end.format("%Y %b %d"))
            };
            ResolvedRange {
                start_ts,
                end_ts,
                display_end_ts: end_exclusive,
                granularity,
                label,
                date_label,
            }
        }
    }
}

/// Read-only SQLite facade over the daemon's database.
///
/// The upstream `waytime::db::Database` opening path creates directories,
/// enables WAL, and runs migrations. A viewer must not do any of that, so this
/// adapter opens an existing file with `SQLITE_OPEN_READ_ONLY` and executes the
/// same clamping SQL as the CLI. It never creates or modifies the database.
struct UsageDb {
    conn: Connection,
}

impl UsageDb {
    fn open_read_only(path: &Path) -> Result<Self, String> {
        if !path.is_file() {
            return Err(format!(
                "No waytime database found at {}. Start the waytime daemon first \
                 (systemctl --user enable --now waytime.service).",
                path.display()
            ));
        }

        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| format!("Could not open waytime database at {}: {e}", path.display()))?;
        conn.busy_timeout(Duration::from_millis(5000))
            .map_err(|e| format!("Could not configure database timeout: {e}"))?;

        let has_activity_table: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'table' AND name = 'activity_intervals'",
                [],
                |row| row.get(0),
            )
            .map_err(|e| format!("Could not read waytime database at {}: {e}", path.display()))?;
        if has_activity_table == 0 {
            return Err(format!(
                "{} is not an initialized waytime database. Start the waytime daemon first.",
                path.display()
            ));
        }

        Ok(Self { conn })
    }

    fn get_summary_range(&self, start_ts: i64, end_ts: i64) -> rusqlite::Result<Vec<AppSummary>> {
        let mut stmt = self.conn.prepare(
            "SELECT app_id, SUM(MAX(0, MIN(ended_at, ?2) - MAX(started_at, ?1))) AS total_duration
             FROM activity_intervals
             WHERE ended_at >= ?1 AND started_at <= ?2
             GROUP BY app_id
             HAVING total_duration > 0
             ORDER BY total_duration DESC",
        )?;

        let rows = stmt.query_map(params![start_ts, end_ts], |row| {
            Ok(AppSummary {
                app_id: row.get(0)?,
                duration_sec: row.get(1)?,
            })
        })?;
        rows.collect()
    }

    fn get_bucketed_summary_range(
        &self,
        buckets: &[(i64, i64)],
    ) -> rusqlite::Result<Vec<BucketSummary>> {
        let mut summaries = Vec::with_capacity(buckets.len());
        for &(start_ts, end_ts) in buckets {
            summaries.push(BucketSummary {
                start_ts,
                end_ts,
                apps: self.get_summary_range(start_ts, end_ts)?,
            });
        }
        Ok(summaries)
    }
}

/// The database path used by the waytime daemon.
pub fn default_db_path() -> Result<PathBuf, String> {
    let data_dir = dirs::data_local_dir()
        .ok_or_else(|| "Could not locate the local data directory".to_string())?;
    Ok(data_dir.join("waytime").join("data.db"))
}

/// Load the snapshot for `selection` from a database file opened read-only.
/// Split from [`load`] so tests can inject a temporary database path.
pub fn load_from_db(
    db_path: &Path,
    config: &Config,
    config_warning: Option<String>,
    selection: Selection,
) -> Result<PeriodData, String> {
    let db = UsageDb::open_read_only(db_path)?;
    let now_ts = Local::now().timestamp();
    let resolved = resolve_selection(selection, now_ts);
    let ResolvedRange {
        start_ts,
        end_ts,
        display_end_ts,
        granularity,
        label,
        date_label,
    } = resolved;
    let edges = bucket_edges(granularity, start_ts, display_end_ts);

    let bucket_summaries = db
        .get_bucketed_summary_range(&edges)
        .map_err(|e| format!("Database query failed: {e}"))?;
    let totals = db
        .get_summary_range(start_ts, end_ts)
        .map_err(|e| format!("Database query failed: {e}"))?;

    let top_apps: Vec<String> = totals
        .iter()
        .take(TOP_APP_LIMIT)
        .map(|app| app.app_id.clone())
        .collect();

    let buckets: Vec<BucketData> = bucket_summaries
        .iter()
        .map(|bucket| {
            let apps: Vec<AppRow> = bucket.apps.iter().map(|app| enrich(app, config)).collect();
            BucketData {
                start_ts: bucket.start_ts,
                end_ts: bucket.end_ts,
                label: bucket_label(granularity, bucket.start_ts),
                range_label: bucket_range_label(granularity, bucket.start_ts, bucket.end_ts),
                total_duration_sec: apps.iter().map(|app| app.duration_sec).sum(),
                is_future: bucket.start_ts > now_ts,
                apps,
            }
        })
        .collect();

    let totals: Vec<AppRow> = totals.iter().map(|app| enrich(app, config)).collect();
    let total_duration_sec = totals.iter().map(|app| app.duration_sec).sum();

    Ok(PeriodData {
        selection,
        label,
        date_label,
        start_ts,
        end_ts,
        granularity,
        buckets,
        totals,
        total_duration_sec,
        top_apps,
        config_warning,
    })
}

/// Read config without creating it. A missing file means defaults; a malformed
/// existing file returns defaults plus a user-visible warning.
fn read_config_at(path: &Path) -> (Config, Option<String>) {
    if !path.exists() {
        return (Config::default(), None);
    }
    match Config::load(Some(path)) {
        Ok(config) => (config, None),
        Err(e) => (
            Config::default(),
            Some(format!(
                "Could not read config.toml ({e}); categories and limits are unavailable."
            )),
        ),
    }
}

fn load_config_read_only() -> (Config, Option<String>) {
    match Config::resolve_path(None) {
        Ok(path) => read_config_at(&path),
        Err(e) => (
            Config::default(),
            Some(format!(
                "Could not determine the waytime config path ({e}); categories and limits are unavailable."
            )),
        ),
    }
}

/// Load the snapshot for `selection` from the user's real database/config.
/// Both are opened read-only; missing files are never created.
pub fn load(selection: Selection) -> Result<PeriodData, String> {
    let db_path = default_db_path()?;
    let (config, warning) = load_config_read_only();
    load_from_db(&db_path, &config, warning, selection)
}

/// Resolve an existing waytime config file for opening in an editor. Never
/// creates the file or its parent directory.
pub fn existing_config_path() -> Result<PathBuf, String> {
    let path = Config::resolve_path(None)
        .map_err(|e| format!("Could not determine the waytime config path: {e}"))?;
    existing_config_at(&path)
}

fn existing_config_at(path: &Path) -> Result<PathBuf, String> {
    if !path.is_file() {
        return Err(format!(
            "No config file found at {}. Start waytime once to create it.",
            path.display()
        ));
    }
    Ok(path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Datelike, TimeZone};
    use std::fs;
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};
    use waytime::db::Database;

    fn local_ts(year: i32, month: u32, day: u32, hour: u32, min: u32, sec: u32) -> i64 {
        Local
            .with_ymd_and_hms(year, month, day, hour, min, sec)
            .unwrap()
            .timestamp()
    }

    fn assert_tiles(edges: &[(i64, i64)], start: i64, end: i64) {
        assert!(!edges.is_empty());
        assert_eq!(edges.first().unwrap().0, start);
        assert_eq!(edges.last().unwrap().1, end);
        for window in edges.windows(2) {
            assert_eq!(window[0].1, window[1].0, "buckets must be contiguous");
        }
        for &(s, e) in edges {
            assert!(e > s, "bucket must have positive width");
        }
    }

    #[test]
    fn hourly_edges_tile_a_full_day() {
        let start = local_ts(2026, 1, 15, 0, 0, 0);
        let end = local_ts(2026, 1, 16, 0, 0, 0);
        let edges = bucket_edges(Granularity::Hourly, start, end);
        assert_tiles(&edges, start, end);
        assert_eq!(edges.len(), 24);
        assert!(edges.iter().all(|&(s, e)| e - s == 3600));
    }

    #[test]
    fn hourly_edges_clip_partial_first_and_last_hours() {
        let start = local_ts(2026, 1, 15, 0, 30, 0);
        let end = local_ts(2026, 1, 15, 2, 15, 0);
        let edges = bucket_edges(Granularity::Hourly, start, end);
        assert_tiles(&edges, start, end);
        assert_eq!(
            edges,
            vec![
                (start, local_ts(2026, 1, 15, 1, 0, 0)),
                (
                    local_ts(2026, 1, 15, 1, 0, 0),
                    local_ts(2026, 1, 15, 2, 0, 0)
                ),
                (local_ts(2026, 1, 15, 2, 0, 0), end),
            ]
        );
    }

    #[test]
    fn daily_edges_tile_a_week() {
        let start = local_ts(2026, 1, 15, 0, 0, 0);
        let end = local_ts(2026, 1, 22, 0, 0, 0);
        let edges = bucket_edges(Granularity::Daily, start, end);
        assert_tiles(&edges, start, end);
        assert_eq!(edges.len(), 7);
    }

    #[test]
    fn edges_tile_dst_transition_days() {
        // US spring-forward 2026-03-08, fall-back 2026-11-01 (only some zones
        // observe these; the tiling invariant must hold regardless).
        for (y, m, d) in [(2026, 3, 8), (2026, 11, 1), (2026, 3, 29), (2026, 10, 25)] {
            let start = local_ts(y, m, d, 0, 0, 0);
            let end = start + 2 * 86400;
            let edges = bucket_edges(Granularity::Daily, start, end);
            assert_tiles(&edges, start, end);
            let hourly = bucket_edges(Granularity::Hourly, start, start + 86400);
            assert_tiles(&hourly, start, start + 86400);
        }
    }

    #[test]
    fn hourly_edges_follow_dst_in_new_york() {
        if std::env::var_os("WAYTIME_GUI_DST_CHILD").is_some() {
            // Spring forward: 2026-03-08 has 23 hours.
            let spring = NaiveDate::from_ymd_opt(2026, 3, 8).unwrap();
            let (start, _) = date_to_day_bounds(spring);
            let (end, _) = date_to_day_bounds(spring.succ_opt().unwrap());
            let edges = bucket_edges(Granularity::Hourly, start, end);
            assert_tiles(&edges, start, end);
            assert_eq!(edges.len(), 23, "spring-forward day must have 23 hours");

            // Fall back: 2026-11-01 has 25 hours, with 01:00 appearing twice.
            let fall = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
            let (start, _) = date_to_day_bounds(fall);
            let (end, _) = date_to_day_bounds(fall.succ_opt().unwrap());
            let edges = bucket_edges(Granularity::Hourly, start, end);
            assert_tiles(&edges, start, end);
            assert_eq!(edges.len(), 25, "fall-back day must have 25 hours");
            assert_eq!(
                edges
                    .iter()
                    .filter(|(start, _)| fmt_ts(*start, "%H:%M") == "01:00")
                    .count(),
                2,
                "the repeated hour must appear twice"
            );
            return;
        }

        // Run the assertions in a child process with a fixed DST timezone so
        // the test works regardless of the host timezone (including UTC CI).
        let exe = std::env::current_exe().expect("locate test binary");
        let status = Command::new(exe)
            .arg("--exact")
            .arg("data::tests::hourly_edges_follow_dst_in_new_york")
            .arg("--nocapture")
            .env("TZ", "America/New_York")
            .env("WAYTIME_GUI_DST_CHILD", "1")
            .status()
            .expect("spawn DST test child");
        assert!(status.success(), "New York DST test failed");
    }

    fn temp_db() -> (Database, std::path::PathBuf) {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("waytime_gui_test_{nonce}.db"));
        let db = Database::open_at(&path).expect("open temp db");
        (db, path)
    }

    #[test]
    fn load_from_db_splits_interval_across_hour_buckets() {
        let (db, path) = temp_db();
        let config = Config::default();
        // Yesterday 14:00 local time (computed via local date so DST days work).
        let yesterday = Local::now().date_naive().pred_opt().expect("date overflow");
        let boundary = local_ts(
            yesterday.year(),
            yesterday.month(),
            yesterday.day(),
            14,
            0,
            0,
        );
        db.insert_interval(
            "firefox",
            "Mozilla Firefox",
            boundary - 1800,
            boundary + 1800,
        )
        .unwrap();
        db.insert_interval("code", "main.rs", boundary - 3600, boundary - 1800)
            .unwrap();

        let data = load_from_db(
            &path,
            &config,
            None,
            Selection::Preset(ReportPeriod::Yesterday),
        )
        .expect("load should succeed");

        let at_boundary = data
            .buckets
            .iter()
            .find(|b| b.start_ts == boundary)
            .expect("a bucket starts at the boundary");
        let before = data
            .buckets
            .iter()
            .find(|b| b.end_ts == boundary)
            .expect("a bucket ends at the boundary");

        let firefox_after = at_boundary
            .apps
            .iter()
            .find(|a| a.app_id == "firefox")
            .expect("firefox after boundary");
        assert_eq!(firefox_after.duration_sec, 1800);

        let firefox_before = before
            .apps
            .iter()
            .find(|a| a.app_id == "firefox")
            .expect("firefox before boundary");
        assert_eq!(firefox_before.duration_sec, 1800);
        assert!(before.apps.iter().any(|a| a.app_id == "code"));

        assert_eq!(data.total_duration_sec, 3600 + 1800);
        assert_eq!(data.top_apps.first().map(String::as_str), Some("firefox"));

        let _ = fs::remove_file(path);
    }

    #[test]
    fn load_from_db_enriches_category_and_limit() {
        let (db, path) = temp_db();
        let mut config = Config::default();
        config
            .categories
            .insert("Development".to_string(), vec!["code".to_string()]);
        config.limits.insert("code".to_string(), "45m".to_string());

        let yesterday = Local::now().date_naive().pred_opt().expect("date overflow");
        let ten = local_ts(
            yesterday.year(),
            yesterday.month(),
            yesterday.day(),
            10,
            0,
            0,
        );
        db.insert_interval("code", "main.rs", ten, ten + 2700)
            .unwrap();

        let data = load_from_db(
            &path,
            &config,
            None,
            Selection::Preset(ReportPeriod::Yesterday),
        )
        .expect("load should succeed");
        let code = data
            .totals
            .iter()
            .find(|a| a.app_id == "code")
            .expect("code in totals");
        assert_eq!(code.category.as_deref(), Some("Development"));
        assert_eq!(code.limit_sec, Some(45 * 60));
        assert!(code.limit_exceeded());

        let _ = fs::remove_file(path);
    }

    #[test]
    fn load_from_db_handles_empty_database() {
        let (_db, path) = temp_db();
        let data = load_from_db(
            &path,
            &Config::default(),
            None,
            Selection::Preset(ReportPeriod::Month),
        )
        .expect("load should succeed");
        assert!(data.totals.is_empty());
        assert_eq!(data.total_duration_sec, 0);
        assert!(!data.buckets.is_empty());
        assert!(data.buckets.iter().all(|b| b.total_duration_sec == 0));
        assert_tiles(
            &data
                .buckets
                .iter()
                .map(|b| (b.start_ts, b.end_ts))
                .collect::<Vec<_>>(),
            data.start_ts,
            data.end_ts,
        );

        let _ = fs::remove_file(path);
    }

    #[test]
    fn load_from_db_today_tiles_full_day_with_future_buckets() {
        let (_db, path) = temp_db();
        let config = Config::default();

        let before = Local::now().timestamp();
        let data = load_from_db(&path, &config, None, Selection::Preset(ReportPeriod::Today))
            .expect("load should succeed");
        let after = Local::now().timestamp();

        // The query range stays CLI-identical (ends at "now")...
        assert!(data.end_ts >= before && data.end_ts <= after);

        // ...but the buckets tile the whole local day, ending at the next
        // midnight (23/24/25 buckets across DST transitions).
        let today = Local::now().date_naive();
        let (midnight, _) = waytime::cli::date_to_day_bounds(today);
        let next_midnight =
            waytime::cli::date_to_day_bounds(today.succ_opt().expect("date overflow")).0;
        assert_eq!(data.start_ts, midnight);
        assert_tiles(
            &data
                .buckets
                .iter()
                .map(|b| (b.start_ts, b.end_ts))
                .collect::<Vec<_>>(),
            midnight,
            next_midnight,
        );

        // Future flags agree with the wall clock (allowing a bucket that
        // starts inside the [before, after] sampling window to be either),
        // and future buckets are empty against an empty database.
        for bucket in &data.buckets {
            if bucket.start_ts <= before {
                assert!(!bucket.is_future);
            }
            if bucket.start_ts > after {
                assert!(
                    bucket.is_future,
                    "bucket at {} should be future",
                    bucket.label
                );
                assert!(bucket.apps.is_empty());
                assert_eq!(bucket.total_duration_sec, 0);
            }
        }

        // The default selection lands on the current (elapsed) bucket.
        let selected = &data.buckets[data.last_elapsed_bucket_index()];
        assert!(!selected.is_future);
        assert!(selected.start_ts <= after && selected.end_ts > before);

        let _ = fs::remove_file(path);
    }

    #[test]
    fn load_from_db_custom_single_day_is_hourly() {
        let (db, path) = temp_db();
        let day = NaiveDate::from_ymd_opt(2026, 1, 15).unwrap();
        let (start, _) = date_to_day_bounds(day);
        db.insert_interval("firefox", "Mozilla Firefox", start + 3600, start + 5400)
            .unwrap();

        let selection = Selection::custom(day, day);
        let data =
            load_from_db(&path, &Config::default(), None, selection).expect("load should succeed");

        assert_eq!(data.label, "2026-01-15");
        assert_eq!(data.date_label, "2026 Jan 15");
        assert_eq!(data.buckets.len(), 24);
        assert_eq!(data.total_duration_sec, 1800);
        assert_eq!(data.buckets[1].total_duration_sec, 1800);
        assert!(data.buckets.iter().all(|b| !b.is_future));
        assert_tiles(
            &data
                .buckets
                .iter()
                .map(|b| (b.start_ts, b.end_ts))
                .collect::<Vec<_>>(),
            data.start_ts,
            data.end_ts,
        );

        let _ = fs::remove_file(path);
    }

    #[test]
    fn load_from_db_custom_range_is_daily_and_normalized() {
        let (db, path) = temp_db();
        let start_day = NaiveDate::from_ymd_opt(2026, 1, 15).unwrap();
        let end_day = NaiveDate::from_ymd_opt(2026, 1, 17).unwrap();
        let (start, _) = date_to_day_bounds(start_day);
        db.insert_interval("firefox", "Mozilla Firefox", start + 60, start + 660)
            .unwrap();
        let (last_start, _) = date_to_day_bounds(end_day);
        db.insert_interval("code", "main.rs", last_start + 60, last_start + 1260)
            .unwrap();

        // Picked end-first on purpose: the range must normalize.
        let selection = Selection::custom(end_day, start_day);
        let data =
            load_from_db(&path, &Config::default(), None, selection).expect("load should succeed");

        assert_eq!(data.label, "2026-01-15 to 2026-01-17");
        assert_eq!(data.date_label, "2026 Jan 15 – 2026 Jan 17");
        assert_eq!(data.buckets.len(), 3);
        assert_eq!(data.buckets[0].total_duration_sec, 600);
        assert_eq!(data.buckets[1].total_duration_sec, 0);
        assert_eq!(data.buckets[2].total_duration_sec, 1200);
        assert_eq!(data.total_duration_sec, 1800);
        assert_tiles(
            &data
                .buckets
                .iter()
                .map(|b| (b.start_ts, b.end_ts))
                .collect::<Vec<_>>(),
            data.start_ts,
            data.end_ts,
        );

        let _ = fs::remove_file(path);
    }

    #[test]
    fn load_from_db_custom_range_ending_today_clamps_to_now() {
        let (_db, path) = temp_db();
        let today = Local::now().date_naive();
        let yesterday = today.pred_opt().expect("date overflow");

        let before = Local::now().timestamp();
        let data = load_from_db(
            &path,
            &Config::default(),
            None,
            Selection::custom(yesterday, today),
        )
        .expect("load should succeed");
        let after = Local::now().timestamp();

        // Totals end at "now", but the daily buckets still tile both whole
        // calendar days (today's bucket starts in the past, so it is not
        // future and its query simply returns today's partial data).
        assert!(data.end_ts >= before && data.end_ts <= after);
        assert_eq!(data.buckets.len(), 2);
        assert!(data.buckets.iter().all(|b| !b.is_future));

        let _ = fs::remove_file(path);
    }

    #[test]
    fn missing_db_is_reported_and_not_created() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("waytime_gui_missing_db_{nonce}"));
        let path = dir.join("data.db");

        let error = load_from_db(
            &path,
            &Config::default(),
            None,
            Selection::Preset(ReportPeriod::Today),
        )
        .expect_err("missing database must be an error");
        assert!(error.contains("No waytime database found"), "{error}");
        assert!(!dir.exists(), "loading must not create the data directory");
        assert!(!path.exists(), "loading must not create a database");
    }

    #[test]
    fn read_only_queries_match_upstream_database() {
        let (db, path) = temp_db();
        let base = local_ts(2026, 1, 15, 10, 0, 0);
        db.insert_interval("firefox", "Mozilla Firefox", base, base + 1800)
            .unwrap();
        db.insert_interval("code", "main.rs", base + 900, base + 3600)
            .unwrap();
        db.insert_interval("firefox", "Mozilla Firefox", base + 7200, base + 9000)
            .unwrap();

        let range = (base - 600, base + 4000);
        let buckets = [
            (base - 600, base + 3600),
            (base + 3600, base + 7200),
            (base + 7200, base + 9600),
        ];
        let upstream_totals = db.get_summary_range(range.0, range.1).unwrap();
        let upstream_buckets = db.get_bucketed_summary_range(&buckets).unwrap();

        let read_only = UsageDb::open_read_only(&path).expect("open read-only");
        assert_eq!(
            read_only.get_summary_range(range.0, range.1).unwrap(),
            upstream_totals
        );
        assert_eq!(
            read_only.get_bucketed_summary_range(&buckets).unwrap(),
            upstream_buckets
        );

        drop(read_only);
        drop(db);
        for suffix in ["", "-wal", "-shm"] {
            let _ = fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[test]
    fn read_only_load_does_not_modify_database_files() {
        let (db, path) = temp_db();
        let yesterday = Local::now().date_naive().pred_opt().expect("date overflow");
        let ten = local_ts(
            yesterday.year(),
            yesterday.month(),
            yesterday.day(),
            10,
            0,
            0,
        );
        db.insert_interval("code", "main.rs", ten, ten + 600)
            .unwrap();
        drop(db);

        let before = fs::read(&path).expect("read db bytes");
        let wal = path.with_extension("db-wal");
        let shm = path.with_extension("db-shm");
        assert!(!wal.exists());
        assert!(!shm.exists());

        let data = load_from_db(
            &path,
            &Config::default(),
            None,
            Selection::Preset(ReportPeriod::Yesterday),
        )
        .expect("read-only load should succeed");
        assert_eq!(data.total_duration_sec, 600);

        assert_eq!(fs::read(&path).expect("reread db bytes"), before);
        // SQLite may create WAL/SHM sidecars for a WAL-mode database even on a
        // read-only connection; it must never alter the database itself.
        let _ = fs::remove_file(&wal);
        let _ = fs::remove_file(&shm);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn config_reads_are_read_only_and_missing_config_stays_absent() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("waytime_gui_config_test_{nonce}"));
        let path = dir.join("sub").join("config.toml");

        // Missing config uses defaults and creates nothing on disk.
        let (config, warning) = read_config_at(&path);
        assert_eq!(config, Config::default());
        assert!(warning.is_none());
        assert!(!dir.exists());

        // The editor helper refuses missing files without creating them.
        assert!(existing_config_at(&path).is_err());
        assert!(!dir.exists());

        // Existing config is parsed and never rewritten.
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "[limits]\ncode = \"45m\"\n").unwrap();
        let (config, warning) = read_config_at(&path);
        assert!(warning.is_none());
        assert_eq!(config.get_limit_seconds("code"), Some(45 * 60));
        assert_eq!(existing_config_at(&path).unwrap(), path);

        // Malformed existing config falls back to defaults with a warning and
        // is preserved untouched for manual editing.
        let malformed = "this is = not valid toml";
        fs::write(&path, malformed).unwrap();
        let (config, warning) = read_config_at(&path);
        assert_eq!(config, Config::default());
        assert!(warning.is_some());
        assert_eq!(existing_config_at(&path).unwrap(), path);
        assert_eq!(fs::read_to_string(&path).unwrap(), malformed);

        let _ = fs::remove_dir_all(&dir);
    }
}
