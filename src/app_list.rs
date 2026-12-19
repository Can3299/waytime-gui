//! Bottom panel: virtualized (`uniform_list`) per-app usage rows.

use gpui::{
    AnyElement, IntoElement, ParentElement, Styled, UniformListScrollHandle, div, px, relative,
    uniform_list,
};

use crate::app_color::color_for;
use crate::format::{format_compact_duration, format_duration, format_share};
use crate::model::AppRow;
use crate::theme::Theme;

// The five text columns share the row width: Application gets a wider
// share (a percentage `flex_basis` head start on top of its equal `flex_1`
// grow — GPUI's `flex_grow` has no ratio parameter), while Category,
// Duration, Share, and Limit split the remainder equally. Category carries
// extra left padding so the Application→Category gap is 1.5× the 12px
// (`gap_3`) between the other columns, and Limit carries extra left padding
// so its text doesn't sit hard against the right-aligned Share column.
const ROW_HEIGHT: f32 = 42.0;

// The list viewport never grows past eight rows; beyond that the
// `uniform_list` scrolls internally (it draws no scrollbar decoration).
const LIST_MAX_HEIGHT: f32 = 336.0;

fn limit_text(row: &AppRow, show_limits: bool) -> String {
    if !show_limits {
        return "—".to_string();
    }
    match row.limit_sec {
        Some(limit) if limit > 0 => {
            let pct = row.duration_sec as f64 / limit as f64 * 100.0;
            format!(
                "{} / {} ({pct:.0}%)",
                format_compact_duration(row.duration_sec),
                format_compact_duration(limit as i64)
            )
        }
        _ => "—".to_string(),
    }
}

fn row_element(
    row: &AppRow,
    theme: &Theme,
    total_duration_sec: i64,
    show_limits: bool,
) -> impl IntoElement {
    let dark = theme.dark;
    let limit_color = if show_limits && row.limit_exceeded() {
        theme.danger
    } else {
        theme.text_muted
    };

    div()
        .flex()
        .w_full()
        .items_center()
        .gap_3()
        .px_4()
        .h(px(ROW_HEIGHT))
        .border_b_1()
        .border_color(crate::theme::with_alpha(theme.grid, 0.55))
        .child(
            div()
                .size_3()
                .rounded_full()
                .flex_none()
                .bg(color_for(&row.app_id, dark)),
        )
        .child(
            div()
                .flex_1()
                .flex_basis(relative(0.14))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_sm()
                .child(row.app_id.clone()),
        )
        .child(
            div()
                .flex_1()
                .overflow_hidden()
                .whitespace_nowrap()
                .pl(px(6.))
                .text_sm()
                .text_color(theme.text_muted)
                .child(row.category.clone().unwrap_or_else(|| "—".to_string())),
        )
        .child(
            div()
                .flex_1()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_sm()
                .text_right()
                .child(format_duration(row.duration_sec)),
        )
        .child(
            div()
                .flex_1()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_sm()
                .text_color(theme.text_muted)
                .text_right()
                .child(format_share(row.duration_sec, total_duration_sec)),
        )
        .child(
            div()
                .flex_1()
                .overflow_hidden()
                .whitespace_nowrap()
                .pl_3()
                .text_sm()
                .text_color(limit_color)
                .child(limit_text(row, show_limits)),
        )
}

/// Column headings matching [`row_element`]'s columns.
///
/// The layout mirrors `row_element` exactly — same container width, padding,
/// gaps, dot spacer, `flex_1` columns with `overflow_hidden`/
/// `whitespace_nowrap`, the wider Application basis, Category's extra left
/// padding (1.5× Application→Category gap), and Limit's extra left
/// padding — so headings and rows share identical column boundaries at any
/// window width.
pub fn headings(theme: &Theme) -> impl IntoElement {
    // `wide` = Application's percentage basis head start; `wide_gap` =
    // Category's extra left padding (after Application); `pad_left` =
    // Limit's extra left padding (after the right-aligned Share column).
    let heading = |text: &'static str, right: bool, wide: bool, wide_gap: bool, pad_left: bool| {
        let mut el = div()
            .flex_1()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_xs()
            .text_color(theme.text_muted)
            .child(text);
        if wide {
            el = el.flex_basis(relative(0.14));
        }
        if wide_gap {
            el = el.pl(px(6.));
        }
        if pad_left {
            el = el.pl_3();
        }
        if right {
            el = el.text_right();
        }
        el
    };

    div()
        .flex()
        .w_full()
        .items_center()
        .gap_3()
        .px_4()
        .pb_2()
        .child(div().size_3().flex_none())
        .child(heading("Application", false, true, false, false))
        .child(heading("Category", false, false, true, false))
        .child(heading("Duration", true, false, false, false))
        .child(heading("Share", true, false, false, false))
        .child(heading("Limit", false, false, false, true))
}

pub fn render_list(
    rows: Vec<AppRow>,
    total_duration_sec: i64,
    show_limits: bool,
    theme: &Theme,
    scroll_handle: UniformListScrollHandle,
) -> AnyElement {
    let theme = *theme;
    let item_count = rows.len();

    uniform_list("app-list", item_count, move |range, _window, _cx| {
        range
            .filter_map(|index| rows.get(index))
            .map(|row| row_element(row, &theme, total_duration_sec, show_limits).into_any_element())
            .collect()
    })
    .track_scroll(scroll_handle)
    .flex_1()
    .max_h(px(LIST_MAX_HEIGHT))
    .w_full()
    .into_any_element()
}
