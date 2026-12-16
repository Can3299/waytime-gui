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
    /// Human-readable header for the list panel, e.g. "Tue 3 Jun, 14:00–15:00".
    pub range_label: String,
    pub apps: Vec<AppRow>,
    pub total_duration_sec: i64,
}

/// Everything rendered for one selected period. Built off the UI thread by
/// [`crate::data`] and then treated as immutable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeriodData {
    pub period: ReportPeriod,
    pub label: String,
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

    pub fn last_bucket_index(&self) -> usize {
        self.buckets.len().saturating_sub(1)
    }

    pub fn has_other_apps(&self) -> bool {
        self.buckets.iter().any(|bucket| {
            bucket
                .apps
                .iter()
                .any(|app| !self.top_apps.iter().any(|top| top == &app.app_id))
        })
    }
}

/// Load lifecycle. Previous data (if any) stays on screen while `Loading`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadState {
    Loading,
    Ready,
    Error(String),
}
