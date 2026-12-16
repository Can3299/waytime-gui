//! Top-center stacked timeline chart.
//!
//! One column per bucket; each column stacks the bucket's per-app durations
//! (top apps of the period in their stable colors, the rest as "Other").
//! Columns are clickable — selecting one drives the bottom list — and report
//! hover so the hovered column can be highlighted.

use std::sync::Arc;

use gpui::{App, ClickEvent, IntoElement, MouseMoveEvent, Window, div, prelude::*, px};

use crate::app_color::{color_for, other_color};
use crate::model::PeriodData;
use crate::theme::Theme;

pub type BucketClickHandler = Arc<dyn Fn(usize, &ClickEvent, &mut Window, &mut App) + 'static>;
pub type BucketHoverHandler = Arc<dyn Fn(usize, &MouseMoveEvent, &mut Window, &mut App) + 'static>;

const PLOT_HEIGHT: f32 = 190.0;

struct Segment {
    app_id: Option<String>, // None = aggregated "Other"
    duration_sec: i64,
}

fn segments_for(data: &PeriodData, bucket_index: usize) -> Vec<Segment> {
    let Some(bucket) = data.bucket(bucket_index) else {
        return Vec::new();
    };
    let mut segments = Vec::new();
    let mut other_sec = 0i64;
    for app in &bucket.apps {
        if data.top_apps.iter().any(|top| top == &app.app_id) {
            segments.push(Segment {
                app_id: Some(app.app_id.clone()),
                duration_sec: app.duration_sec,
            });
        } else {
            other_sec += app.duration_sec;
        }
    }
    if other_sec > 0 {
        segments.push(Segment {
            app_id: None,
            duration_sec: other_sec,
        });
    }
    segments
}

pub fn render_chart(
    data: &PeriodData,
    theme: &Theme,
    selected_bucket: usize,
    hovered_bucket: Option<usize>,
    on_click: BucketClickHandler,
    on_hover: BucketHoverHandler,
) -> impl IntoElement {
    let _ = hovered_bucket; // hover feedback is via the CSS-style .hover() above
    let dark = theme.dark;
    let max_total = data
        .buckets
        .iter()
        .map(|bucket| bucket.total_duration_sec)
        .max()
        .unwrap_or(0)
        .max(1) as f32;

    let mut columns = div()
        .flex()
        .h(px(PLOT_HEIGHT))
        .border_b_1()
        .border_color(theme.grid)
        .pb(px(0.));

    let mut labels = div().flex().mt_2();

    let bucket_count = data.buckets.len();
    let label_step = bucket_count.div_ceil(8).max(1);

    for (index, bucket) in data.buckets.iter().enumerate() {
        let is_selected = index == selected_bucket;

        let mut column = div()
            .id(("bucket", index))
            .flex_1()
            .h_full()
            .flex()
            .flex_col()
            .justify_end()
            .gap(px(1.))
            .px(px(1.))
            .rounded_sm()
            .cursor_pointer()
            .bg(if is_selected {
                crate::theme::with_alpha(theme.accent, 0.18)
            } else {
                theme.surface
            })
            .hover(move |this| this.bg(theme.surface_alt));

        if bucket.total_duration_sec <= 0 {
            column = column.child(div().w_full().h(px(3.)).rounded_sm().bg(theme.grid));
        } else {
            // Largest segment at the bottom: iterate smallest-first so the
            // biggest app sits on the baseline.
            let mut segments = segments_for(data, index);
            segments.reverse();
            for segment in segments {
                let height = (segment.duration_sec as f32 / max_total * PLOT_HEIGHT).max(2.0);
                let color = match &segment.app_id {
                    Some(app_id) => color_for(app_id, dark),
                    None => other_color(dark),
                };
                column = column.child(div().w_full().h(px(height)).rounded_sm().bg(color));
            }
        }

        let click_handler = Arc::clone(&on_click);
        column = column
            .on_click(move |event, window, cx| click_handler(index, event, window, cx))
            .on_mouse_move({
                let hover_handler = Arc::clone(&on_hover);
                move |event, window, cx| hover_handler(index, event, window, cx)
            });

        columns = columns.child(column);

        let show_label = index % label_step == 0 || index + 1 == bucket_count;
        labels = labels.child(
            div()
                .flex_1()
                .text_center()
                .text_xs()
                .text_color(if is_selected {
                    theme.text
                } else {
                    theme.text_muted
                })
                .child(if show_label {
                    bucket.label.clone()
                } else {
                    String::new()
                }),
        );
    }

    let mut legend = div().flex().flex_wrap().gap_3().mt_3();
    for app_id in &data.top_apps {
        legend = legend.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .size_2()
                        .rounded_full()
                        .flex_none()
                        .bg(color_for(app_id, dark)),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(app_id.clone()),
                ),
        );
    }
    if data.has_other_apps() {
        legend = legend.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .size_2()
                        .rounded_full()
                        .flex_none()
                        .bg(other_color(dark)),
                )
                .child(div().text_xs().text_color(theme.text_muted).child("Other")),
        );
    }

    div()
        .flex()
        .flex_col()
        .child(columns)
        .child(labels)
        .child(legend)
}
