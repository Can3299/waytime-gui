//! UI-facing data model: one immutable snapshot drives both the chart and the list.

use waytime::cli::ReportPeriod;

/// One application's usage inside a bucket (or the whole period), enriched with
/// config-derived category/limit information.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppRow {
    pub app_id: String,
    pub duration_sec: i64,
    pub category: Option<String>,
    pub limit_sec: Option<u64>,
}

impl AppRow {
    pub fn limit_exceeded(&self) -> bool {
        self.limit_sec
            .is_some_and(|limit| limit > 0 && self.duration_sec >= limit as i64)
    }
}

/// One chart interval (an hour or a day, depending on the period).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BucketData {
    pub start_ts: i64,
    pub end_ts: i64,
    /// Short axis label, e.g. "14:00" or "Tue 03 Jun".
    pub label: String,
    /// Header for the list panel in Interval mode: just the bucket's time
    /// range for hourly buckets, e.g. "14:00–15:00" (the date alone for
    /// daily buckets, whose midnight-to-midnight times would be useless).
    pub range_label: String,
    pub apps: Vec<AppRow>,
    pub total_duration_sec: i64,
    /// True for buckets that start after the snapshot was taken (Today's
    /// remaining hours). Rendered faded and not selectable; the bucket
    /// containing "now" is not future.
    pub is_future: bool,
}

/// Everything rendered for one selected period. Built off the UI thread by
/// [`crate::data`] and then treated as immutable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeriodData {
    pub period: ReportPeriod,
    pub label: String,
    /// Full date(s) behind `label`, e.g. "2026 Dec 15" for Today/Yesterday
    /// or "2026 Dec 10 – 2026 Dec 16" for Week/Month.
    pub date_label: String,
    pub start_ts: i64,
    pub end_ts: i64,
    pub buckets: Vec<BucketData>,
    /// Whole-period per-app totals, sorted by duration descending.
    pub totals: Vec<AppRow>,
    pub total_duration_sec: i64,
    /// Apps shown with individual colors in the chart (top N of the period).
    pub top_apps: Vec<String>,
    /// Non-fatal config problem to surface as a warning strip, if any.
    pub config_warning: Option<String>,
}

impl PeriodData {
    pub fn bucket(&self, index: usize) -> Option<&BucketData> {
        self.buckets.get(index)
    }

    /// Index of the most recent bucket that has already started (the current
    /// partial bucket for live periods). Used as the default selection so
    /// future buckets are never auto-selected.
    pub fn last_elapsed_bucket_index(&self) -> usize {
        self.buckets
            .iter()
            .rposition(|bucket| !bucket.is_future)
            .unwrap_or(0)
    }
}

/// Load lifecycle. Previous data (if any) stays on screen while `Loading`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadState {
    Loading,
    Ready,
    Error(String),
}
