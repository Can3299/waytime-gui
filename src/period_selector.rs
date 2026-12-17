//! Segmented pill selector (period picker and list-mode toggle).

use std::sync::Arc;

use gpui::{AnyElement, App, ClickEvent, IntoElement, Window, div, prelude::*, px};

use crate::theme::Theme;

pub type SegmentedHandler<T> = Arc<dyn Fn(T, &ClickEvent, &mut Window, &mut App) + 'static>;

pub fn segmented<T>(
    options: &[(T, &'static str)],
    current: Option<T>,
    theme: &Theme,
    id_prefix: &'static str,
    on_select: SegmentedHandler<T>,
) -> impl IntoElement
where
    T: Copy + PartialEq + 'static,
{
    segmented_with_trailing(options, current, theme, id_prefix, on_select, None)
}

pub fn segmented_with_trailing<T>(
    options: &[(T, &'static str)],
    current: Option<T>,
    theme: &Theme,
    id_prefix: &'static str,
    on_select: SegmentedHandler<T>,
    trailing: Option<AnyElement>,
) -> impl IntoElement
where
    T: Copy + PartialEq + 'static,
{
    let mut container = div()
        .id(id_prefix)
        .flex()
        .flex_none()
        .gap_1()
        .p_1()
        .rounded_full()
        .border_1()
        .border_color(theme.border)
        .bg(theme.surface_alt);

    for (index, &(value, label)) in options.iter().enumerate() {
        let is_selected = Some(value) == current;
        let handler = Arc::clone(&on_select);
        let mut button = div()
            .id((id_prefix, index))
            .px_3()
            .py(px(3.))
            .rounded_full()
            .cursor_pointer()
            .text_sm()
            .flex_none()
            .whitespace_nowrap()
            .bg(if is_selected {
                theme.accent
            } else {
                theme.surface_alt
            })
            .text_color(if is_selected {
                theme.accent_text
            } else {
                theme.text_muted
            })
            .on_click(move |event, window, cx| handler(value, event, window, cx));

        if !is_selected {
            let hover_bg = theme.surface;
            button = button.hover(move |this| this.bg(hover_bg));
        }

        container = container.child(button.child(label));
    }

    if let Some(trailing) = trailing {
        container = container.child(trailing);
    }

    container
}
