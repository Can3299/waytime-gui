//! Bottom panel: virtualized (`uniform_list`) per-app usage rows.

use gpui::{
    AnyElement, IntoElement, ParentElement, Styled, UniformListScrollHandle, div, px, uniform_list,
};

use crate::app_color::color_for;
use crate::format::{format_compact_duration, format_duration, format_share};
use crate::model::AppRow;
use crate::theme::Theme;

pub const COL_CATEGORY_W: f32 = 132.0;
pub const COL_DURATION_W: f32 = 118.0;
pub const COL_SHARE_W: f32 = 68.0;
pub const COL_LIMIT_W: f32 = 196.0;
const ROW_HEIGHT: f32 = 42.0;

fn limit_text(row: &AppRow) -> String {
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

fn row_element(row: &AppRow, theme: &Theme, total_duration_sec: i64) -> impl IntoElement {
    let dark = theme.dark;
    let limit_color = if row.limit_exceeded() {
        theme.danger
    } else {
        theme.text_muted
    };

    div()
        .flex()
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
                .overflow_hidden()
                .whitespace_nowrap()
                .text_sm()
                .child(row.app_id.clone()),
        )
        .child(
            div()
                .w(px(COL_CATEGORY_W))
                .flex_none()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_sm()
                .text_color(theme.text_muted)
                .child(row.category.clone().unwrap_or_else(|| "—".to_string())),
        )
        .child(
            div()
                .w(px(COL_DURATION_W))
                .flex_none()
                .text_sm()
                .text_right()
                .child(format_duration(row.duration_sec)),
        )
        .child(
            div()
                .w(px(COL_SHARE_W))
                .flex_none()
                .text_sm()
                .text_color(theme.text_muted)
                .text_right()
                .child(format_share(row.duration_sec, total_duration_sec)),
        )
        .child(
            div()
                .w(px(COL_LIMIT_W))
                .flex_none()
                .text_sm()
                .text_color(limit_color)
                .child(limit_text(row)),
        )
}

/// Column headings matching [`row_element`] widths.
pub fn headings(theme: &Theme) -> impl IntoElement {
    let heading = |text: &'static str, width: Option<f32>, right: bool| {
        let mut el = div()
            .flex_none()
            .text_xs()
            .text_color(theme.text_muted)
            .child(text);
        if let Some(width) = width {
            el = el.w(px(width));
        } else {
            el = el.flex_1();
        }
        if right {
            el = el.text_right();
        }
        el
    };

    div()
        .flex()
        .items_center()
        .gap_3()
        .px_4()
        .pb_2()
        .child(div().size_3().flex_none())
        .child(heading("Application", None, false))
        .child(heading("Category", Some(COL_CATEGORY_W), false))
        .child(heading("Duration", Some(COL_DURATION_W), true))
        .child(heading("Share", Some(COL_SHARE_W), true))
        .child(heading("Limit", Some(COL_LIMIT_W), false))
}

pub fn render_list(
    rows: Vec<AppRow>,
    total_duration_sec: i64,
    theme: &Theme,
    scroll_handle: UniformListScrollHandle,
) -> AnyElement {
    let theme = *theme;
    let item_count = rows.len();

    uniform_list("app-list", item_count, move |range, _window, _cx| {
        range
            .filter_map(|index| rows.get(index))
            .map(|row| row_element(row, &theme, total_duration_sec).into_any_element())
            .collect()
    })
    .track_scroll(scroll_handle)
    .flex_1()
    .into_any_element()
}
