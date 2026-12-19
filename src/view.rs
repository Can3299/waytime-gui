//! Root view: owns UI state, spawns data loads, composes the panels.
//!
//! All database/file IO happens in `data::load` on the background executor;
//! `render` only reads the last completed snapshot, so the chart and the list
//! always show the same data and rendering never blocks on SQLite.

use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use chrono::{Local, NaiveDate};
use gpui::{
    App, ClickEvent, Context, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, Rgba, ScrollStrategy, Styled, Subscription,
    UniformListScrollHandle, Window, WindowAppearance, deferred, div, img, prelude::*, px, svg,
};
use waytime::cli::ReportPeriod;

use crate::app_list;
use crate::chart::{BucketClickHandler, render_chart};
use crate::data;
use crate::date_picker::{
    DateClickHandler, DateHoverHandler, DismissHandler, KeyHandler, PickerAction, SimpleHandler,
    first_of_month, render_calendar, resolve_click, step_month, within_range_cap,
};
use crate::format::format_duration;
use crate::model::{LoadState, PeriodData, Selection};
use crate::period_selector::{SegmentedHandler, segmented, segmented_with_trailing};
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
    selection: Selection,
    data: Option<PeriodData>,
    load_state: LoadState,
    selected_bucket: usize,
    bucket_pinned: bool,
    list_mode: ListMode,
    appearance: WindowAppearance,
    loaded_on: Option<NaiveDate>,
    dismissed_warning: Option<String>,
    action_error: Option<String>,
    request_id: u64,
    scroll_handle: UniformListScrollHandle,
    // Calendar popover state. `pending_start` is the first click of a
    // range still being picked; `picker_cursor` is the hovered/keyboard
    // day driving the range preview.
    calendar_open: bool,
    visible_month: NaiveDate,
    pending_start: Option<NaiveDate>,
    picker_cursor: Option<NaiveDate>,
    calendar_focus: FocusHandle,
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
            selection: Selection::Preset(ReportPeriod::Today),
            data: None,
            load_state: LoadState::Loading,
            selected_bucket: 0,
            bucket_pinned: false,
            list_mode: ListMode::Bucket,
            appearance,
            loaded_on: None,
            dismissed_warning: None,
            action_error: None,
            request_id: 0,
            scroll_handle: UniformListScrollHandle::new(),
            calendar_open: false,
            visible_month: first_of_month(Local::now().date_naive()),
            pending_start: None,
            picker_cursor: None,
            calendar_focus: cx.focus_handle(),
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
    /// The loop ends when the view entity is gone. Selections that have become
    /// static still refresh once when their meaning changes at midnight.
    fn start_poll(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(30))
                    .await;
                let alive = this
                    .update(cx, |this, cx| {
                        if this
                            .selection
                            .needs_refresh(Local::now().date_naive(), this.loaded_on)
                        {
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
        let selection = self.selection;
        self.load_state = LoadState::Loading;

        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { data::load(selection) })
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
                        this.loaded_on = Some(Local::now().date_naive());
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
        self.close_calendar();
        let selection = Selection::Preset(period);
        if self.selection != selection {
            self.selection = selection;
            self.bucket_pinned = false;
            self.list_mode = ListMode::Bucket;
            self.begin_load(cx);
        }
        cx.notify();
    }

    /// Close the calendar popover, discarding any half-picked range.
    /// The committed selection is untouched.
    fn close_calendar(&mut self) {
        self.calendar_open = false;
        self.pending_start = None;
        self.picker_cursor = None;
    }

    fn toggle_calendar(&mut self, cx: &mut Context<Self>) {
        if self.calendar_open {
            self.close_calendar();
        } else {
            self.calendar_open = true;
            self.pending_start = None;
            self.picker_cursor = None;
            // Open on the month the current selection starts in, so a
            // custom range reopens where the user left it.
            let anchor = match self.selection {
                Selection::Custom { start, .. } => start,
                Selection::Preset(_) => Local::now().date_naive(),
            };
            self.visible_month = first_of_month(anchor);
        }
        cx.notify();
    }

    /// Apply a day click from the calendar (mouse click_count, or the
    /// keyboard equivalent fed through the same path).
    fn on_date_picked(&mut self, date: NaiveDate, click_count: usize, cx: &mut Context<Self>) {
        let today = Local::now().date_naive();
        if date > today {
            return;
        }
        match resolve_click(self.pending_start, date, click_count) {
            PickerAction::BeginPending(start) => {
                self.pending_start = Some(start);
                // Clear the cursor after anchoring the start so the day shows
                // as a committed anchor; hovering it again previews the
                // single-day (click-again) target, and moving to another day
                // previews the range.
                self.picker_cursor = None;
                cx.notify();
            }
            PickerAction::CommitSingle(day) => self.commit_custom(day, day, cx),
            PickerAction::CommitRange(start, end) => self.commit_custom(start, end, cx),
        }
    }

    fn commit_custom(&mut self, start: NaiveDate, end: NaiveDate, cx: &mut Context<Self>) {
        let selection = Selection::custom(start, end);
        self.close_calendar();
        if self.selection != selection {
            self.selection = selection;
            self.bucket_pinned = false;
            self.list_mode = ListMode::Bucket;
            self.begin_load(cx);
        }
        cx.notify();
    }

    fn step_calendar_month(&mut self, months: i32, cx: &mut Context<Self>) {
        let today = Local::now().date_naive();
        let next = step_month(self.visible_month, months);
        // Never navigate into a month with no selectable dates.
        if next <= first_of_month(today) {
            self.visible_month = next;
            self.picker_cursor = None;
        }
        cx.notify();
    }

    /// Keyboard control for the open popover: Escape closes, arrows move
    /// the cursor day (clamped to today and to the range cap), Enter and
    /// Space pick the cursor day through the same path as a mouse click.
    fn on_calendar_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let today = Local::now().date_naive();
        match event.keystroke.key.as_str() {
            "escape" => {
                self.close_calendar();
                cx.notify();
            }
            "left" | "arrowleft" | "arrow-left" => self.move_cursor(-1, today, cx),
            "right" | "arrowright" | "arrow-right" => self.move_cursor(1, today, cx),
            "up" | "arrowup" | "arrow-up" => self.move_cursor(-7, today, cx),
            "down" | "arrowdown" | "arrow-down" => self.move_cursor(7, today, cx),
            "enter" | "space" => {
                if let Some(date) = self.picker_cursor.or(self.pending_start) {
                    self.on_date_picked(date, 1, cx);
                }
            }
            _ => {}
        }
    }

    fn move_cursor(&mut self, delta_days: i64, today: NaiveDate, cx: &mut Context<Self>) {
        let base = self.picker_cursor.or(self.pending_start).unwrap_or(today);
        let Some(candidate) = base.checked_add_signed(chrono::Duration::days(delta_days)) else {
            return;
        };
        if candidate > today {
            return;
        }
        if self
            .pending_start
            .is_some_and(|start| !within_range_cap(start, candidate))
        {
            return;
        }
        self.picker_cursor = Some(candidate);
        // Follow the cursor across month boundaries.
        self.visible_month = first_of_month(candidate);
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

    fn calendar_toggle_handler(cx: &Context<Self>) -> BucketClickHandler {
        let weak = cx.weak_entity();
        Arc::new(move |_, _, _, cx| {
            let _ = weak.update(cx, |this, cx| this.toggle_calendar(cx));
        })
    }

    fn calendar_dismiss_handler(cx: &Context<Self>) -> DismissHandler {
        let weak = cx.weak_entity();
        Arc::new(move |_, _, cx| {
            let _ = weak.update(cx, |this, cx| {
                if this.calendar_open {
                    this.close_calendar();
                    cx.notify();
                }
            });
        })
    }

    fn date_click_handler(cx: &Context<Self>) -> DateClickHandler {
        let weak = cx.weak_entity();
        Arc::new(move |date, click_count, _, _, cx| {
            let _ = weak.update(cx, |this, cx| this.on_date_picked(date, click_count, cx));
        })
    }

    fn date_hover_handler(cx: &Context<Self>) -> DateHoverHandler {
        let weak = cx.weak_entity();
        Arc::new(move |date, _, _, cx| {
            let _ = weak.update(cx, |this, cx| {
                if this.picker_cursor != Some(date) {
                    this.picker_cursor = Some(date);
                    cx.notify();
                }
            });
        })
    }

    fn calendar_prev_month_handler(cx: &Context<Self>) -> SimpleHandler {
        let weak = cx.weak_entity();
        Arc::new(move |_, _, cx| {
            let _ = weak.update(cx, |this, cx| this.step_calendar_month(-1, cx));
        })
    }

    fn calendar_next_month_handler(cx: &Context<Self>) -> SimpleHandler {
        let weak = cx.weak_entity();
        Arc::new(move |_, _, cx| {
            let _ = weak.update(cx, |this, cx| this.step_calendar_month(1, cx));
        })
    }

    fn calendar_key_handler(cx: &Context<Self>) -> KeyHandler {
        let weak = cx.weak_entity();
        Arc::new(move |event, _, cx| {
            let _ = weak.update(cx, |this, cx| this.on_calendar_key(event, cx));
        })
    }

    fn dismiss_warning_handler(cx: &Context<Self>, warning: String) -> BucketClickHandler {
        let weak = cx.weak_entity();
        Arc::new(move |_, _, _, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.dismissed_warning = Some(warning.clone());
                cx.notify();
            });
        })
    }

    fn dismiss_action_error_handler(cx: &Context<Self>) -> BucketClickHandler {
        let weak = cx.weak_entity();
        Arc::new(move |_, _, _, cx| {
            let _ = weak.update(cx, |this, cx| {
                this.action_error = None;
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

    /// Inline calendar trigger and popover for the period selector. The
    /// trigger sits inside the segmented container right of "Month"; the
    /// popover is anchored to a `relative` wrapper and `deferred` (with a
    /// higher priority than the window-wide dismiss layer) so it paints
    /// over the chart/list beneath it.
    fn calendar_button(&self, cx: &Context<Self>, theme: &Theme) -> impl IntoElement {
        let handler = Self::calendar_toggle_handler(cx);
        let is_custom = self.selection.custom_range().is_some();
        // Accent-tinted icon signals "open" or "a custom selection is active".
        let icon_color = if self.calendar_open || is_custom {
            theme.accent
        } else {
            theme.text_muted
        };
        let (surface, surface_alt, border, text) =
            (theme.surface, theme.surface_alt, theme.border, theme.text);
        let mut button = div()
            .id("calendar")
            .flex()
            .items_center()
            .justify_center()
            .flex_none()
            .w(px(26.))
            .h(px(26.))
            .rounded_full()
            .cursor_pointer()
            .text_color(icon_color)
            .hover(move |this| this.bg(surface))
            .tooltip(move |_window, cx| {
                cx.new(|_| IconTooltip {
                    label: "Pick a date or range",
                    bg: surface_alt,
                    border,
                    text,
                })
                .into()
            })
            .on_click(move |event, window, cx| handler(0, event, window, cx))
            .child(
                svg()
                    .path(crate::CALENDAR_ICON_PATH)
                    .text_color(icon_color)
                    .w(px(15.))
                    .h(px(15.))
                    .flex_none(),
            );
        if self.calendar_open {
            button = button.bg(surface_alt);
        }

        let today = Local::now().date_naive();
        let popover = if self.calendar_open {
            Some(
                deferred(render_calendar(
                    theme,
                    self.visible_month,
                    today,
                    self.pending_start,
                    self.picker_cursor,
                    self.selection.custom_range(),
                    &self.calendar_focus,
                    Self::date_click_handler(cx),
                    Self::date_hover_handler(cx),
                    Self::calendar_prev_month_handler(cx),
                    Self::calendar_next_month_handler(cx),
                    Self::calendar_key_handler(cx),
                ))
                .with_priority(1),
            )
        } else {
            None
        };

        let mut wrapper = div()
            .id("calendar-picker")
            .relative()
            .flex_none()
            .child(button);
        if let Some(popover) = popover {
            wrapper = wrapper.child(popover);
        }
        wrapper
    }

    /// Full-window transparent layer below the open calendar popover.
    /// Clicks outside the popover land here and dismiss it; clicks inside
    /// the popover (which has a higher deferred priority and occludes
    /// this layer) reach the calendar controls instead.
    fn calendar_dismiss_layer(&self, cx: &Context<Self>) -> impl IntoElement {
        let dismiss = Self::calendar_dismiss_handler(cx);
        deferred(
            div()
                .id("calendar-dismiss")
                .absolute()
                .top(px(0.))
                .left(px(0.))
                .w_full()
                .h_full()
                .occlude()
                .on_mouse_down(gpui::MouseButton::Left, move |event, window, cx| {
                    dismiss(event, window, cx)
                }),
        )
        .with_priority(0)
    }

    /// Open the existing waytime config file in the system's default editor.
    /// Missing-file resolution and the editor launch run on the background
    /// executor (see [`data::existing_config_path`]); failures are shown in the
    /// UI instead of being lost on stderr.
    fn open_config(&mut self, cx: &mut Context<Self>) {
        self.action_error = None;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    data::existing_config_path().and_then(|path| open_in_default_editor(&path))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.action_error = result.err();
                cx.notify();
            });
        })
        .detach();
    }

    fn notice_strip(
        &self,
        theme: &Theme,
        message: &str,
        id: &'static str,
        action_label: &'static str,
        handler: BucketClickHandler,
    ) -> impl IntoElement {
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
                    .child(message.to_string()),
            )
            .child(
                div()
                    .id(id)
                    .flex_none()
                    .px_2()
                    .py(px(2.))
                    .rounded_md()
                    .cursor_pointer()
                    .text_sm()
                    .text_color(theme.danger)
                    .hover(move |this| this.bg(crate::theme::with_alpha(theme.danger, 0.18)))
                    .on_click(move |event, window, cx| handler(0, event, window, cx))
                    .child(action_label),
            )
    }

    fn warning_strip(&self, cx: &Context<Self>, theme: &Theme, warning: &str) -> impl IntoElement {
        self.notice_strip(
            theme,
            warning,
            "dismiss-warning",
            "Dismiss",
            Self::dismiss_warning_handler(cx, warning.to_string()),
        )
    }

    fn load_error_strip(
        &self,
        cx: &Context<Self>,
        theme: &Theme,
        message: &str,
    ) -> impl IntoElement {
        self.notice_strip(
            theme,
            message,
            "retry-load",
            "Retry",
            Self::refresh_handler(cx),
        )
    }

    fn action_error_strip(
        &self,
        cx: &Context<Self>,
        theme: &Theme,
        message: &str,
    ) -> impl IntoElement {
        self.notice_strip(
            theme,
            message,
            "dismiss-action-error",
            "Dismiss",
            Self::dismiss_action_error_handler(cx),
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
                Self::bucket_click_handler(cx),
            ))
    }

    fn list_card(&self, cx: &Context<Self>, theme: &Theme, data: &PeriodData) -> impl IntoElement {
        let whole_period = self.list_mode == ListMode::WholePeriod || data.buckets.is_empty();
        let show_limits = data.shows_daily_limits(whole_period);
        let (header, rows, total) = if whole_period {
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
                        Some(self.list_mode),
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
                show_limits,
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // While the calendar is open it owns keyboard focus (Escape,
        // arrows, Enter); focusing an already-focused handle is a no-op.
        if self.calendar_open && !self.calendar_focus.is_focused(window) {
            self.calendar_focus.focus(window);
        }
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
                    .child(segmented_with_trailing(
                        PERIOD_OPTIONS,
                        match self.selection {
                            Selection::Preset(period) => Some(period),
                            Selection::Custom { .. } => None,
                        },
                        &theme,
                        "period",
                        Self::period_handler(cx),
                        Some(self.calendar_button(cx, &theme).into_any_element()),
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

        if self.calendar_open {
            root = root.child(self.calendar_dismiss_layer(cx));
        }

        if let Some(error) = self.action_error.clone() {
            root = root.child(self.action_error_strip(cx, &theme, &error));
        }

        match &self.data {
            Some(data) => {
                if let Some(warning) = &data.config_warning
                    && self.dismissed_warning.as_deref() != Some(warning.as_str())
                {
                    root = root.child(self.warning_strip(cx, &theme, warning));
                }
                if let LoadState::Error(message) = &self.load_state {
                    root = root.child(self.load_error_strip(cx, &theme, message));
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
