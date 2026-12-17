//! Calendar popover for picking one day or a date range.
//!
//! The pure core (grid math, month stepping, click resolution) is
//! GPUI-free and unit-tested below; `render_calendar` only draws the
//! state a `WaytimeView` hands in and reports interactions back through
//! handlers, following the `weak_entity` pattern used elsewhere.
//!
//! Interaction contract:
//! - double-click a day → that single day;
//! - click a day, then another → the inclusive range between them
//!   (either order; a second click on the same day also commits it);
//! - ranges are capped at [`MAX_RANGE_DAYS`] days; dates that would
//!   exceed the cap (or lie in the future) are disabled.

use std::sync::Arc;

use chrono::{Datelike, NaiveDate};
use gpui::{
    App, ClickEvent, FocusHandle, FontWeight, InteractiveElement, IntoElement, KeyDownEvent,
    MouseDownEvent, MouseMoveEvent, ParentElement, Styled, Window, div, prelude::*, px,
};

use crate::theme::{Theme, with_alpha};

pub type DateClickHandler =
    Arc<dyn Fn(NaiveDate, usize, &ClickEvent, &mut Window, &mut App) + 'static>;
pub type DateHoverHandler =
    Arc<dyn Fn(NaiveDate, &MouseMoveEvent, &mut Window, &mut App) + 'static>;
pub type SimpleHandler = Arc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;
pub type KeyHandler = Arc<dyn Fn(&KeyDownEvent, &mut Window, &mut App) + 'static>;
pub type MouseDownOutHandler = Arc<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>;

/// Longest selectable custom range, inclusive. Daily buckets mean one
/// database query per day; past a year the chart stops being legible and
/// the load stops being cheap, so the picker disables farther dates.
pub const MAX_RANGE_DAYS: i64 = 366;

/// First day of `date`'s month.
pub fn first_of_month(date: NaiveDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(date.year(), date.month(), 1).expect("valid y/m")
}

/// The month `months` away from the month containing `first` (any day of
/// a month works as input; the result is that month's first day).
pub fn step_month(first: NaiveDate, months: i32) -> NaiveDate {
    let total = first.year() * 12 + (first.month() as i32 - 1) + months;
    NaiveDate::from_ymd_opt(total.div_euclid(12), (total.rem_euclid(12) + 1) as u32, 1)
        .expect("valid y/m")
}

/// The `(date, in_visible_month)` cells of a Monday-first calendar grid:
/// always 6 rows × 7, filled with the neighboring months' days at the
/// edges so the popover keeps a fixed height and month-boundary ranges
/// can be picked without flipping months.
pub fn calendar_cells(visible_first: NaiveDate) -> Vec<(NaiveDate, bool)> {
    let offset = visible_first.weekday().num_days_from_monday() as i64;
    let grid_start = visible_first - chrono::Duration::days(offset);
    (0..42)
        .map(|i| {
            let date = grid_start + chrono::Duration::days(i);
            let in_month =
                date.year() == visible_first.year() && date.month() == visible_first.month();
            (date, in_month)
        })
        .collect()
}

/// True when `date` can still be the other endpoint of a range starting
/// at `start` without exceeding [`MAX_RANGE_DAYS`] inclusive days.
pub fn within_range_cap(start: NaiveDate, date: NaiveDate) -> bool {
    (date - start).num_days().abs() < MAX_RANGE_DAYS
}

fn inclusive_days(a: NaiveDate, b: NaiveDate) -> i64 {
    (b - a).num_days().abs() + 1
}

fn normalized(a: NaiveDate, b: NaiveDate) -> (NaiveDate, NaiveDate) {
    if a <= b { (a, b) } else { (b, a) }
}

/// What a click on a day cell means, given the pending start (if any).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerAction {
    /// No range in progress: this date becomes the pending start.
    BeginPending(NaiveDate),
    /// Commit exactly this day (double-click, or fast second Enter).
    CommitSingle(NaiveDate),
    /// Commit the inclusive range (normalized, either click order).
    CommitRange(NaiveDate, NaiveDate),
}

pub fn resolve_click(
    pending: Option<NaiveDate>,
    date: NaiveDate,
    click_count: usize,
) -> PickerAction {
    if click_count >= 2 {
        return PickerAction::CommitSingle(date);
    }
    match pending {
        None => PickerAction::BeginPending(date),
        Some(start) if within_range_cap(start, date) => {
            let (start, end) = normalized(start, date);
            PickerAction::CommitRange(start, end)
        }
        // Beyond the cap: restart instead of committing an over-long range.
        Some(_) => PickerAction::BeginPending(date),
    }
}

/// The range to shade in the grid: the hover/keyboard preview around a
/// pending start if there is one, else the committed custom selection.
fn effective_range(
    pending: Option<NaiveDate>,
    cursor: Option<NaiveDate>,
    committed_custom: Option<(NaiveDate, NaiveDate)>,
) -> Option<(NaiveDate, NaiveDate)> {
    if let Some(start) = pending {
        return Some(match cursor {
            Some(cursor_date) if within_range_cap(start, cursor_date) => {
                normalized(start, cursor_date)
            }
            _ => (start, start),
        });
    }
    committed_custom
}

fn format_day(date: NaiveDate) -> String {
    date.format("%a %d %b").to_string()
}

fn hint_text(pending: Option<NaiveDate>, cursor: Option<NaiveDate>) -> String {
    match pending {
        None => "Double-click one day, or click two dates for a range.".to_string(),
        Some(start) => match cursor {
            Some(cursor_date) if cursor_date != start && within_range_cap(start, cursor_date) => {
                let (lo, hi) = normalized(start, cursor_date);
                format!(
                    "{} – {} · {} days — click to confirm",
                    format_day(lo),
                    format_day(hi),
                    inclusive_days(lo, hi)
                )
            }
            _ => format!("{} selected — click an end date", format_day(start)),
        },
    }
}

const WEEKDAY_LABELS: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];

#[allow(clippy::too_many_arguments)]
pub fn render_calendar(
    theme: &Theme,
    visible_month: NaiveDate,
    today: NaiveDate,
    pending: Option<NaiveDate>,
    cursor: Option<NaiveDate>,
    committed_custom: Option<(NaiveDate, NaiveDate)>,
    focus_handle: &FocusHandle,
    on_day_click: DateClickHandler,
    on_day_hover: DateHoverHandler,
    on_prev_month: SimpleHandler,
    on_next_month: SimpleHandler,
    on_today: SimpleHandler,
    on_key_down: KeyHandler,
) -> impl IntoElement {
    let cells = calendar_cells(visible_month);
    let range = effective_range(pending, cursor, committed_custom);
    let can_go_next = visible_month < first_of_month(today);
    let accent = theme.accent;
    let surface_alt = theme.surface_alt;

    let mut grid = div().flex().flex_col().gap_1();
    for (row_index, row) in cells.chunks(7).enumerate() {
        let mut row_div = div().flex().gap_1();
        for (col_index, &(date, in_month)) in row.iter().enumerate() {
            let cell_index = row_index * 7 + col_index;
            let is_disabled =
                date > today || pending.is_some_and(|start| !within_range_cap(start, date));
            let is_endpoint = range.is_some_and(|(lo, hi)| date == lo || date == hi);
            let in_range = range.is_some_and(|(lo, hi)| lo < date && date < hi);
            let is_today = date == today;
            let is_cursor = cursor == Some(date);

            let mut cell = div()
                .id(("calendar-day", cell_index))
                .flex_1()
                .h(px(36.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .text_sm();

            if is_endpoint {
                cell = cell
                    .bg(accent)
                    .text_color(theme.accent_text)
                    .font_weight(FontWeight::SEMIBOLD);
            } else if in_range {
                cell = cell.bg(with_alpha(accent, 0.16)).text_color(theme.text);
            } else if is_disabled {
                cell = cell.text_color(with_alpha(theme.text_muted, 0.45));
            } else if is_today {
                cell = cell
                    .border_1()
                    .border_color(accent)
                    .text_color(accent)
                    .font_weight(FontWeight::SEMIBOLD);
                if is_cursor {
                    cell = cell.bg(surface_alt);
                }
            } else {
                if is_cursor {
                    cell = cell.bg(surface_alt);
                }
                cell = cell.text_color(if in_month {
                    theme.text
                } else {
                    theme.text_muted
                });
            }

            if !is_disabled {
                let click_handler = Arc::clone(&on_day_click);
                let hover_handler = Arc::clone(&on_day_hover);
                let hover_bg = surface_alt;
                cell = cell
                    .cursor_pointer()
                    .hover(move |this| this.bg(hover_bg))
                    .on_click(move |event, window, cx| {
                        click_handler(date, event.click_count(), event, window, cx)
                    })
                    .on_mouse_move(move |event, window, cx| hover_handler(date, event, window, cx));
            }

            row_div = row_div.child(cell.child(date.day().to_string()));
        }
        grid = grid.child(row_div);
    }

    let prev_handler = on_prev_month;
    let prev_button = div()
        .id("calendar-prev-month")
        .px_2()
        .py(px(2.))
        .rounded_md()
        .cursor_pointer()
        .text_color(theme.text_muted)
        .hover(move |this| this.bg(surface_alt))
        .on_click(move |event, window, cx| prev_handler(event, window, cx))
        .child("‹");

    let next_handler = on_next_month;
    let mut next_button = div()
        .id("calendar-next-month")
        .px_2()
        .py(px(2.))
        .rounded_md()
        .text_color(if can_go_next {
            theme.text_muted
        } else {
            with_alpha(theme.text_muted, 0.35)
        })
        .child("›");
    if can_go_next {
        next_button = next_button
            .cursor_pointer()
            .hover(move |this| this.bg(surface_alt))
            .on_click(move |event, window, cx| next_handler(event, window, cx));
    }

    let mut weekday_row = div().flex().gap_1();
    for label in WEEKDAY_LABELS {
        weekday_row = weekday_row.child(
            div()
                .flex_1()
                .text_center()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_muted)
                .child(label),
        );
    }

    let today_handler = on_today;
    let hint = hint_text(pending, cursor);

    div()
        .id("calendar-popover")
        .track_focus(focus_handle)
        .on_key_down(move |event, window, cx| on_key_down(event, window, cx))
        .absolute()
        .top(px(40.))
        .right(px(0.))
        .w(px(300.))
        .flex()
        .flex_col()
        .gap_3()
        .p_3()
        .rounded_xl()
        .border_1()
        .border_color(theme.border)
        .bg(theme.surface)
        .shadow_lg()
        .occlude()
        .child(
            div()
                .flex()
                .items_center()
                .child(prev_button)
                .child(
                    div()
                        .flex_1()
                        .text_center()
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(visible_month.format("%B %Y").to_string()),
                )
                .child(next_button),
        )
        .child(weekday_row)
        .child(grid)
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(hint),
                )
                .child(
                    div()
                        .id("calendar-today")
                        .flex_none()
                        .px_3()
                        .py(px(2.))
                        .rounded_full()
                        .cursor_pointer()
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.surface_alt)
                        .text_color(theme.text)
                        .text_sm()
                        .hover(move |this| this.bg(theme.surface))
                        .on_click(move |event, window, cx| today_handler(event, window, cx))
                        .child("Today"),
                ),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Datelike;

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    #[test]
    fn grid_is_always_42_monday_first_cells() {
        // Feb 2026 starts on a Sunday: 6 leading January days.
        let cells = calendar_cells(date(2026, 2, 1));
        assert_eq!(cells.len(), 42);
        assert_eq!(cells[0], (date(2026, 1, 26), false));
        assert_eq!(cells[6], (date(2026, 2, 1), true));
        assert_eq!(cells[6].0.weekday().num_days_from_monday(), 6);
        // Trailing March days fill the last row, still not in-month.
        assert_eq!(cells[41], (date(2026, 3, 8), false));
        // Consecutive cells are consecutive days (no gaps/dupes).
        for pair in cells.windows(2) {
            assert_eq!((pair[1].0 - pair[0].0).num_days(), 1);
        }
    }

    #[test]
    fn grid_covers_leap_february() {
        let cells = calendar_cells(date(2028, 2, 1));
        let in_month = cells.iter().filter(|(_, in_month)| *in_month).count();
        assert_eq!(in_month, 29);
        assert!(cells.contains(&(date(2028, 2, 29), true)));
    }

    #[test]
    fn step_month_rolls_over_years() {
        assert_eq!(step_month(date(2026, 12, 1), 1), date(2027, 1, 1));
        assert_eq!(step_month(date(2026, 1, 1), -1), date(2025, 12, 1));
        assert_eq!(step_month(date(2026, 6, 15), 2), date(2026, 8, 1));
    }

    #[test]
    fn click_resolution_covers_single_range_and_reversed() {
        let a = date(2026, 1, 10);
        let b = date(2026, 1, 16);

        // First click only pends; double-click commits the single day.
        assert_eq!(resolve_click(None, a, 1), PickerAction::BeginPending(a));
        assert_eq!(resolve_click(None, a, 2), PickerAction::CommitSingle(a));
        assert_eq!(resolve_click(Some(a), a, 2), PickerAction::CommitSingle(a));

        // Second click commits the range, in either order; a slow second
        // click on the pending day itself commits that day as a range.
        assert_eq!(
            resolve_click(Some(a), b, 1),
            PickerAction::CommitRange(a, b)
        );
        assert_eq!(
            resolve_click(Some(b), a, 1),
            PickerAction::CommitRange(a, b)
        );
        assert_eq!(
            resolve_click(Some(a), a, 1),
            PickerAction::CommitRange(a, a)
        );
    }

    #[test]
    fn range_cap_is_366_inclusive_days() {
        let start = date(2026, 1, 1);
        let last_ok = date(2027, 1, 1); // 366 inclusive days
        let too_far = date(2027, 1, 2); // 367 inclusive days
        assert!(within_range_cap(start, last_ok));
        assert_eq!(inclusive_days(start, last_ok), 366);
        assert!(!within_range_cap(start, too_far));
        assert_eq!(
            resolve_click(Some(start), too_far, 1),
            PickerAction::BeginPending(too_far)
        );
    }
}
