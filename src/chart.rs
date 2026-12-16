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
        let is_future = bucket.is_future;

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
            .bg(if is_selected {
                crate::theme::with_alpha(theme.accent, 0.12)
            } else if is_future {
                crate::theme::with_alpha(theme.surface_alt, 0.35)
            } else {
                theme.surface
            });

        // Future hours are display-only placeholders: no pointer affordance,
        // no hover, no click (selecting one would show an empty interval).
        if !is_future {
            column = column
                .cursor_pointer()
                .hover(move |this| this.bg(theme.surface_alt));
        }

        if bucket.total_duration_sec <= 0 {
            let stub_color = if is_future {
                crate::theme::with_alpha(theme.grid, 0.35)
            } else {
                theme.grid
            };
            column = column.child(div().w_full().h(px(3.)).rounded_sm().bg(stub_color));
        } else {
            // Largest segment at the bottom: iterate smallest-first so the
            // biggest app sits on the baseline.
            let mut segments = segments_for(data, index);
            segments.reverse();
            for segment in segments {
                let height = (segment.duration_sec as f32 / max_total * PLOT_HEIGHT).max(2.0);
                let mut color = match &segment.app_id {
                    Some(app_id) => color_for(app_id, dark),
                    None => other_color(dark),
                };
                if is_future {
                    // Defensive: future buckets should be empty, but fade
                    // any stray data (e.g. clock skew) the same way.
                    color = crate::theme::with_alpha(color, 0.35);
                }
                column = column.child(div().w_full().h(px(height)).rounded_sm().bg(color));
            }
        }

        if !is_future {
            let click_handler = Arc::clone(&on_click);
            column = column
                .on_click(move |event, window, cx| click_handler(index, event, window, cx))
                .on_mouse_move({
                    let hover_handler = Arc::clone(&on_hover);
                    move |event, window, cx| hover_handler(index, event, window, cx)
                });
        }

        columns = columns.child(column);

        let show_label = index % label_step == 0 || index + 1 == bucket_count;
        labels = labels.child(
            div()
                .flex_1()
                .text_center()
                .text_xs()
                .text_color(if is_selected {
                    theme.text
                } else if is_future {
                    crate::theme::with_alpha(theme.text_muted, 0.55)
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

    div()
        .flex()
        .flex_col()
        .child(columns)
        .child(labels)
}
