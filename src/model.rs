//! UI-facing data model: one immutable snapshot drives both the chart and the list.

use chrono::NaiveDate;
use waytime::cli::ReportPeriod;

/// Chart bucket size. Hourly for single days (Today/Yesterday presets and a
/// one-day custom pick), daily for everything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Granularity {
    Hourly,
    Daily,
}

/// What the user is looking at: a named preset period (resolved through
/// `waytime::cli::get_range_for_period`, identical to the CLI) or a custom
/// inclusive date range picked in the calendar popover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    Preset(ReportPeriod),
    Custom { start: NaiveDate, end: NaiveDate },
}

impl Selection {
    /// Custom range from two picked dates, normalized so `start <= end`
    /// (the second click may be earlier than the first).
    pub fn custom(start: NaiveDate, end: NaiveDate) -> Self {
        let (start, end) = if start <= end {
            (start, end)
        } else {
            (end, start)
        };
        Self::Custom { start, end }
    }

    /// The custom range, if this selection is one.
    pub fn custom_range(&self) -> Option<(NaiveDate, NaiveDate)> {
        match self {
            Self::Custom { start, end } => Some((*start, *end)),
            Self::Preset(_) => None,
        }
    }

    /// True when the selection includes `today`, i.e. its data is still
    /// being recorded and it should keep refreshing on the 30 s poll.
    /// Every preset except Yesterday includes today by construction.
    pub fn includes_today(&self, today: NaiveDate) -> bool {
        match self {
            Self::Preset(period) => *period != ReportPeriod::Yesterday,
            Self::Custom { start, end } => *start <= today && today <= *end,
        }
    }

    /// True when the snapshot for this selection may have changed since it was
    /// loaded on `loaded_on`. Live selections refresh every poll; `Yesterday`
    /// is static within a day but resolves to a new date at midnight; custom
    /// ranges get one final refresh after the day they included rolls over so
    /// the tail of that day is not missed.
    pub fn needs_refresh(&self, today: NaiveDate, loaded_on: Option<NaiveDate>) -> bool {
        match self {
            Self::Preset(ReportPeriod::Yesterday) => loaded_on != Some(today),
            Self::Preset(_) => true,
            Self::Custom { .. } => {
                self.includes_today(today)
                    || loaded_on.is_some_and(|day| day != today && self.includes_today(day))
            }
        }
    }

    /// Whether values for this selection represent a single calendar day (the
    /// scope configured daily limits apply to). Week/Month and multi-day custom
    /// ranges are not daily scopes.
    pub fn is_daily_scope(&self) -> bool {
        match self {
            Self::Preset(period) => {
                matches!(period, ReportPeriod::Today | ReportPeriod::Yesterday)
            }
            Self::Custom { start, end } => start == end,
        }
    }
}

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
    pub selection: Selection,
    pub label: String,
    /// Full date(s) behind `label`, e.g. "2026 Dec 15" for Today/Yesterday
    /// or "2026 Dec 10 – 2026 Dec 16" for Week/Month.
    pub date_label: String,
    pub start_ts: i64,
    pub end_ts: i64,
    pub granularity: Granularity,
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

    /// Daily limits are only meaningful for a whole single day or a daily
    /// bucket. Hourly buckets and multi-day whole-period totals must not be
    /// compared against a daily limit.
    pub fn shows_daily_limits(&self, whole_period: bool) -> bool {
        if whole_period || self.buckets.is_empty() {
            self.selection.is_daily_scope()
        } else {
            self.granularity == Granularity::Daily
        }
    }
}

/// Load lifecycle. Previous data (if any) stays on screen while `Loading`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadState {
    Loading,
    Ready,
    Error(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    #[test]
    fn yesterday_refreshes_once_when_the_calendar_day_changes() {
        let day1 = date(2026, 12, 16);
        let day2 = date(2026, 12, 17);
        let yesterday = Selection::Preset(ReportPeriod::Yesterday);

        assert!(!yesterday.needs_refresh(day1, Some(day1)));
        assert!(yesterday.needs_refresh(day2, Some(day1)));
        assert!(!yesterday.needs_refresh(day2, Some(day2)));
    }

    #[test]
    fn live_selections_refresh_and_old_custom_ranges_do_not() {
        let day1 = date(2026, 12, 16);
        let day2 = date(2026, 12, 17);
        let old_custom = Selection::custom(date(2026, 12, 1), date(2026, 12, 5));

        assert!(Selection::Preset(ReportPeriod::Today).needs_refresh(day2, Some(day2)));
        assert!(Selection::Preset(ReportPeriod::Week).needs_refresh(day2, Some(day2)));
        assert!(!old_custom.needs_refresh(day2, Some(day1)));
        assert!(!old_custom.needs_refresh(day1, Some(day1)));

        // A custom range that included the old "today" gets one final reload
        // after midnight, then stops.
        let ending_today = Selection::custom(day1, day1);
        assert!(ending_today.needs_refresh(day2, Some(day1)));
        assert!(!ending_today.needs_refresh(day2, Some(day2)));
    }

    #[test]
    fn daily_scopes_are_limited_to_single_days() {
        assert!(Selection::Preset(ReportPeriod::Today).is_daily_scope());
        assert!(Selection::Preset(ReportPeriod::Yesterday).is_daily_scope());
        assert!(!Selection::Preset(ReportPeriod::Week).is_daily_scope());
        assert!(!Selection::Preset(ReportPeriod::Month).is_daily_scope());

        let day = date(2026, 12, 17);
        assert!(Selection::custom(day, day).is_daily_scope());
        assert!(!Selection::custom(date(2026, 12, 16), day).is_daily_scope());
    }

    #[test]
    fn daily_limits_are_hidden_for_hour_buckets_and_multi_day_totals() {
        let make = |selection, granularity| PeriodData {
            selection,
            label: String::new(),
            date_label: String::new(),
            start_ts: 0,
            end_ts: 1,
            granularity,
            buckets: vec![BucketData {
                start_ts: 0,
                end_ts: 1,
                label: String::new(),
                range_label: String::new(),
                apps: Vec::new(),
                total_duration_sec: 0,
                is_future: false,
            }],
            totals: Vec::new(),
            total_duration_sec: 0,
            top_apps: Vec::new(),
            config_warning: None,
        };

        let day = date(2026, 12, 17);
        let hourly = make(Selection::Preset(ReportPeriod::Today), Granularity::Hourly);
        assert!(!hourly.shows_daily_limits(false));
        assert!(hourly.shows_daily_limits(true));

        let weekly = make(Selection::Preset(ReportPeriod::Week), Granularity::Daily);
        assert!(weekly.shows_daily_limits(false));
        assert!(!weekly.shows_daily_limits(true));

        let multi_day = make(
            Selection::custom(date(2026, 12, 16), day),
            Granularity::Daily,
        );
        assert!(multi_day.shows_daily_limits(false));
        assert!(!multi_day.shows_daily_limits(true));
    }
}
