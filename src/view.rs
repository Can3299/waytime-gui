//! Root view: owns UI state, spawns data loads, composes the panels.
//!
//! All database/file IO happens in `data::load` on the background executor;
//! `render` only reads the last completed snapshot, so the chart and the list
//! always show the same data and rendering never blocks on SQLite.

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Render, ScrollStrategy,
    Styled, Subscription, UniformListScrollHandle, Window, WindowAppearance, div, img,
    prelude::*, px,
};
use waytime::cli::ReportPeriod;

use crate::app_list;
use crate::chart::{BucketClickHandler, BucketHoverHandler, render_chart};
use crate::data;
use crate::format::format_duration;
use crate::model::{LoadState, PeriodData};
use crate::period_selector::{SegmentedHandler, segmented};
use crate::theme::Theme;

const PERIOD_OPTIONS: &[(ReportPeriod, &str)] = &[
    (ReportPeriod::Today, "Today"),
    (ReportPeriod::Yesterday, "Yesterday"),
    (ReportPeriod::Week, "Week"),
    (ReportPeriod::Month, "Month"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListMode {
    /// Apps used during the selected chart interval.
    Bucket,
    /// Apps used during the whole selected period.
    WholePeriod,
}

const LIST_MODE_OPTIONS: &[(ListMode, &str)] = &[
    (ListMode::Bucket, "Interval"),
    (ListMode::WholePeriod, "Whole period"),
];

pub struct WaytimeView {
    period: ReportPeriod,
    data: Option<PeriodData>,
    load_state: LoadState,
    selected_bucket: usize,
    bucket_pinned: bool,
    list_mode: ListMode,
    hovered_bucket: Option<usize>,
    appearance: WindowAppearance,
    warning_dismissed: bool,
    request_id: u64,
    scroll_handle: UniformListScrollHandle,
    _appearance_subscription: Subscription,
}

impl WaytimeView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let appearance = window.appearance();
        let appearance_subscription = cx.observe_window_appearance(window, |this, window, cx| {
            this.appearance = window.appearance();
            cx.notify();
        });

        let view = Self {
            period: ReportPeriod::Today,
            data: None,
            load_state: LoadState::Loading,
            selected_bucket: 0,
            bucket_pinned: false,
            list_mode: ListMode::Bucket,
            hovered_bucket: None,
            appearance,
            warning_dismissed: false,
            request_id: 0,
            scroll_handle: UniformListScrollHandle::new(),
            _appearance_subscription: appearance_subscription,
        };
        view.start_poll(cx);
        view
    }

    /// Kick off the first load (called once after construction).
    pub fn start_load(&mut self, cx: &mut Context<Self>) {
        self.begin_load(cx);
    }

    /// Refresh every 30 s (the daemon's heartbeat cadence) for live periods.
    /// The loop ends when the view entity is gone.
    fn start_poll(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(30))
                    .await;
                let alive = this
                    .update(cx, |this, cx| {
                        if this.period != ReportPeriod::Yesterday {
                            this.begin_load(cx);
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    fn begin_load(&mut self, cx: &mut Context<Self>) {
        self.request_id += 1;
        let request_id = self.request_id;
        let period = self.period;
        self.load_state = LoadState::Loading;

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { data::load(period) })
                .await;
            let _ = this.update(cx, |this, cx| {
                // A newer load superseded this one; drop the stale result.
                if this.request_id != request_id {
                    return;
                }
                match result {
                    Ok(data) => {
                        if !this.bucket_pinned {
                            this.selected_bucket = data.last_elapsed_bucket_index();
                        }
                        this.selected_bucket = this
                            .selected_bucket
                            .min(data.last_elapsed_bucket_index());
                        this.data = Some(data);
                        this.load_state = LoadState::Ready;
                        this.warning_dismissed = false;
                    }
                    Err(message) => {
                        this.load_state = LoadState::Error(message);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn select_period(&mut self, period: ReportPeriod, cx: &mut Context<Self>) {
        if self.period != period {
            self.period = period;
            self.bucket_pinned = false;
            self.list_mode = ListMode::Bucket;
            self.hovered_bucket = None;
            self.begin_load(cx);
        }
        cx.notify();
    }

    fn select_bucket(&mut self, index: usize, cx: &mut Context<Self>) {
        self.selected_bucket = index;
        self.bucket_pinned = true;
        self.list_mode = ListMode::Bucket;
        self.scroll_handle.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn period_handler(cx: &Context<Self>) -> SegmentedHandler<ReportPeriod> {
        let weak = cx.weak_entity();
        Arc::new(move |period, _, _, cx| {
            let _ = weak.update(cx, |this, cx| this.select_period(period, cx));
        })
    }

    fn list_mode_handler(cx: &Context<Self>) -> SegmentedHandler<ListMode> {
        let weak = cx.weak_entity();
        Arc::new(move |mode, _, _, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.list_mode = mode;
                this.scroll_handle.scroll_to_item(0, ScrollStrategy::Top);
                cx.notify();
            });
        })
    }

    fn refresh_handler(cx: &Context<Self>) -> BucketClickHandler {
        let weak = cx.weak_entity();
        Arc::new(move |_, _, _, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.begin_load(cx);
                cx.notify();
            });
        })
    }

    fn bucket_click_handler(cx: &Context<Self>) -> BucketClickHandler {
        let weak = cx.weak_entity();
        Arc::new(move |index, _, _, cx| {
            let _ = weak.update(cx, |this, cx| this.select_bucket(index, cx));
        })
    }

    fn bucket_hover_handler(cx: &Context<Self>) -> BucketHoverHandler {
        let weak = cx.weak_entity();
        Arc::new(move |index, _, _, cx| {
            let _ = weak.update(cx, |this, cx| {
                if this.hovered_bucket != Some(index) {
                    this.hovered_bucket = Some(index);
                    cx.notify();
                }
            });
        })
    }

    fn dismiss_warning_handler(cx: &Context<Self>) -> BucketClickHandler {
        let weak = cx.weak_entity();
        Arc::new(move |_, _, _, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.warning_dismissed = true;
                cx.notify();
            });
        })
    }

    fn refresh_button(&self, cx: &Context<Self>, theme: &Theme) -> impl IntoElement {
        let handler = Self::refresh_handler(cx);
        div()
            .id("refresh")
            .flex_none()
            .px_3()
            .py(px(6.))
            .rounded_full()
            .cursor_pointer()
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .text_color(theme.text)
            .text_sm()
            .whitespace_nowrap()
            .hover(move |this| this.bg(theme.surface_alt))
            .on_click(move |event, window, cx| handler(0, event, window, cx))
            .child(if self.load_state == LoadState::Loading {
                "Updating…"
            } else {
                "↻ Refresh"
            })
    }

    fn warning_strip(&self, cx: &Context<Self>, theme: &Theme, warning: &str) -> impl IntoElement {
        let handler = Self::dismiss_warning_handler(cx);
        div()
            .flex()
            .items_center()
            .gap_3()
            .mx_5()
            .mb_4()
            .px_3()
            .py_2()
            .rounded_lg()
            .bg(crate::theme::with_alpha(theme.danger, 0.12))
            .child(
                div()
                    .flex_1()
                    .text_sm()
                    .text_color(theme.danger)
                    .child(warning.to_string()),
            )
            .child(
                div()
                    .id("dismiss-warning")
                    .flex_none()
                    .px_2()
                    .py(px(2.))
                    .rounded_md()
                    .cursor_pointer()
                    .text_sm()
                    .text_color(theme.danger)
                    .hover(move |this| this.bg(crate::theme::with_alpha(theme.danger, 0.18)))
                    .on_click(move |event, window, cx| handler(0, event, window, cx))
                    .child("Dismiss"),
            )
    }

    fn chart_card(&self, cx: &Context<Self>, theme: &Theme, data: &PeriodData) -> impl IntoElement {
        let selected = self.selected_bucket.min(data.last_elapsed_bucket_index());
        let selected_label = data
            .bucket(selected)
            .map(|bucket| bucket.range_label.clone())
            .unwrap_or_default();

        // Full-bleed: the chart section spans the window edge-to-edge (the
        // internal padding keeps the title/labels inset and aligned with the
        // header and list card). No rounding or frame — they'd be clipped
        // by the window edges.
        div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .p_5()
            .bg(theme.surface)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(data.label.clone()),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.text_muted)
                            .child(selected_label),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text)
                            .child(format!(
                                "Total {}",
                                format_duration(data.total_duration_sec)
                            )),
                    ),
            )
            .child(render_chart(
                data,
                theme,
                selected,
                self.hovered_bucket,
                Self::bucket_click_handler(cx),
                Self::bucket_hover_handler(cx),
            ))
    }

    fn list_card(&self, cx: &Context<Self>, theme: &Theme, data: &PeriodData) -> impl IntoElement {
        let (header, rows, total) =
            if self.list_mode == ListMode::WholePeriod || data.buckets.is_empty() {
                (
                    format!("{} — whole period", data.label),
                    data.totals.clone(),
                    data.total_duration_sec,
                )
            } else {
                let selected = self.selected_bucket.min(data.last_elapsed_bucket_index());
                let bucket = data.bucket(selected).expect("bucket index clamped");
                (
                    bucket.range_label.clone(),
                    bucket.apps.clone(),
                    bucket.total_duration_sec,
                )
            };

        let mut card = div()
            .flex()
            .flex_col()
            .flex_1()
            .mx_5()
            .mb_5()
            .mt_4()
            .rounded_xl()
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_4()
                    .pt_4()
                    .pb_3()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(header),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.text_muted)
                            .child(format_duration(total)),
                    )
                    .child(div().flex_1())
                    .child(segmented(
                        LIST_MODE_OPTIONS,
                        self.list_mode,
                        theme,
                        "list-mode",
                        Self::list_mode_handler(cx),
                    )),
            )
            .child(app_list::headings(theme));

        if rows.is_empty() {
            let handler = Self::refresh_handler(cx);
            card = card.child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .p_6()
                    .child(
                        div()
                            .text_base()
                            .text_color(theme.text)
                            .child("No activity recorded for this interval."),
                    )
                    .child(div().text_sm().text_color(theme.text_muted).child(
                        "Is the waytime daemon running? \
                                 (systemctl --user status waytime)",
                    ))
                    .child(
                        div()
                            .id("empty-refresh")
                            .mt_2()
                            .px_3()
                            .py(px(6.))
                            .rounded_full()
                            .cursor_pointer()
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.surface_alt)
                            .text_color(theme.text)
                            .text_sm()
                            .hover(move |this| this.bg(theme.surface))
                            .on_click(move |event, window, cx| handler(0, event, window, cx))
                            .child("↻ Refresh"),
                    ),
            );
        } else {
            card = card.child(app_list::render_list(
                rows,
                total,
                theme,
                self.scroll_handle.clone(),
            ));
        }

        card
    }

    fn status_panel(
        &self,
        cx: &Context<Self>,
        theme: &Theme,
        title: String,
        detail: String,
        retry: bool,
    ) -> impl IntoElement {
        let mut panel = div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .mx_5()
            .mb_5()
            .p_6()
            .rounded_xl()
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .child(
                div()
                    .text_lg()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text)
                    .child(title),
            )
            .child(div().text_sm().text_color(theme.text_muted).child(detail));

        if retry {
            let handler = Self::refresh_handler(cx);
            panel = panel.child(
                div()
                    .id("retry")
                    .mt_3()
                    .px_4()
                    .py(px(7.))
                    .rounded_full()
                    .cursor_pointer()
                    .bg(theme.accent)
                    .text_color(theme.accent_text)
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .on_click(move |event, window, cx| handler(0, event, window, cx))
                    .child("Retry"),
            );
        }

        panel
    }
}

impl Render for WaytimeView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::for_appearance(self.appearance);

        let mut root = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.bg)
            .text_color(theme.text)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_5()
                    .pt_4()
                    .pb_4()
                    .child(
                        img(crate::ICON_PATH)
                            .flex_none()
                            .w(px(28.))
                            .h(px(28.)),
                    )
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Waytime"),
                    )
                    .child(div().flex_1())
                    .child(segmented(
                        PERIOD_OPTIONS,
                        self.period,
                        &theme,
                        "period",
                        Self::period_handler(cx),
                    ))
                    .child(self.refresh_button(cx, &theme)),
            );

        match &self.data {
            Some(data) => {
                if !self.warning_dismissed
                    && let Some(warning) = &data.config_warning
                {
                    root = root.child(self.warning_strip(cx, &theme, warning));
                }
                root = root
                    .child(self.chart_card(cx, &theme, data))
                    .child(self.list_card(cx, &theme, data));
            }
            None => {
                let panel = match &self.load_state {
                    LoadState::Error(message) => self.status_panel(
                        cx,
                        &theme,
                        "Couldn't load usage data".to_string(),
                        message.clone(),
                        true,
                    ),
                    _ => self.status_panel(
                        cx,
                        &theme,
                        "Loading your usage…".to_string(),
                        "Reading the waytime database.".to_string(),
                        false,
                    ),
                };
                root = root.child(panel.into_any_element());
            }
        }

        root
    }
}
