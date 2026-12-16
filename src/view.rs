//! Root view: owns UI state, spawns data loads, composes the panels.
//!
//! All database/file IO happens in `data::load` on the background executor;
//! `render` only reads the last completed snapshot, so the chart and the list
//! always show the same data and rendering never blocks on SQLite.

use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    App, ClickEvent, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Render,
    Rgba, ScrollStrategy, Styled, Subscription, UniformListScrollHandle, Window, WindowAppearance,
    div, img, prelude::*, px, svg,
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

/// Tooltip body for the icon-only navbar buttons, which have no text label
/// of their own. Colors are captured from the theme at render time.
struct IconTooltip {
    label: &'static str,
    bg: Rgba,
    border: Rgba,
    text: Rgba,
}

impl Render for IconTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py(px(3.))
            .rounded_md()
            .border_1()
            .border_color(self.border)
            .bg(self.bg)
            .text_color(self.text)
            .text_sm()
            .whitespace_nowrap()
            .child(self.label)
    }
}

/// Open `path` with the desktop's default application for it (the default
/// text editor for a `.toml` file) via `xdg-open`. Passing the path directly
/// avoids any URL encoding or portal `file://` handling. `xdg-open` exits
/// once the handler is launched; a thread reaps it so neither the UI nor a
/// zombie process is left waiting.
fn open_in_default_editor(path: &Path) -> Result<(), String> {
    let mut child = std::process::Command::new("xdg-open")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not launch xdg-open for {}: {e}", path.display()))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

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
                        this.selected_bucket =
                            this.selected_bucket.min(data.last_elapsed_bucket_index());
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

    /// Circular navbar button showing only a tinted monochrome icon. The
    /// `svg()` element paints with its *own* text color (it does not inherit
    /// the container's), so `icon_color` is set on both the button and the
    /// icon itself.
    fn navbar_icon_button(
        id: &'static str,
        icon_path: &'static str,
        tooltip: &'static str,
        theme: &Theme,
        icon_color: Rgba,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> impl IntoElement {
        let (border, surface, surface_alt, text) =
            (theme.border, theme.surface, theme.surface_alt, theme.text);
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .flex_none()
            .w(px(32.))
            .h(px(32.))
            .rounded_full()
            .cursor_pointer()
            .border_1()
            .border_color(border)
            .bg(surface)
            .text_color(icon_color)
            .hover(move |this| this.bg(surface_alt))
            .tooltip(move |_window, cx| {
                cx.new(|_| IconTooltip {
                    label: tooltip,
                    bg: surface_alt,
                    border,
                    text,
                })
                .into()
            })
            .on_click(on_click)
            .child(
                svg()
                    .path(icon_path)
                    .text_color(icon_color)
                    .w(px(16.))
                    .h(px(16.))
                    .flex_none(),
            )
    }

    fn refresh_button(&self, cx: &Context<Self>, theme: &Theme) -> impl IntoElement {
        let handler = Self::refresh_handler(cx);
        let (tooltip, icon_color) = if self.load_state == LoadState::Loading {
            ("Refreshing…", theme.text_muted)
        } else {
            ("Refresh", theme.text)
        };
        Self::navbar_icon_button(
            "refresh",
            crate::REFRESH_ICON_PATH,
            tooltip,
            theme,
            icon_color,
            move |event, window, cx| handler(0, event, window, cx),
        )
    }

    fn config_button(&self, cx: &Context<Self>, theme: &Theme) -> impl IntoElement {
        let weak = cx.weak_entity();
        Self::navbar_icon_button(
            "edit-config",
            crate::EDIT_ICON_PATH,
            "Edit config file",
            theme,
            theme.text,
            move |_event, _window, cx| {
                let _ = weak.update(cx, |this, cx| this.open_config(cx));
            },
        )
    }

    /// Open the waytime config file in the system's default editor. Path
    /// resolution/creation and the editor launch run on the background
    /// executor (see [`data::ensure_config_path`]). Failures have no UI
    /// surface, so they go to stderr.
    fn open_config(&self, cx: &mut Context<Self>) {
        cx.background_executor()
            .spawn(async move {
                let opened = data::ensure_config_path()
                    .and_then(|path| open_in_default_editor(&path));
                if let Err(message) = opened {
                    eprintln!("waytime-gui: {message}");
                }
            })
            .detach();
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
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.text_muted)
                            .child(data.date_label.clone()),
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
                    data.label.clone(),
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
            .mx_3()
            .mb_3()
            .mt_3()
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
                    .py_2()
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
                    .pt_2()
                    .pb_2()
                    .child(img(crate::ICON_PATH).flex_none().w(px(20.)).h(px(20.)))
                    .child(
                        div()
                            .text_lg()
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
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .gap_2()
                            .child(self.refresh_button(cx, &theme))
                            .child(self.config_button(cx, &theme)),
                    ),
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
