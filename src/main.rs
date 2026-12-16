mod app_color;
mod app_list;
mod chart;
mod data;
mod format;
mod model;
mod period_selector;
mod theme;
mod view;

use gpui::{App, Application, Bounds, WindowBounds, WindowOptions, prelude::*, px, size};

use view::WaytimeView;

fn main() {
    Application::new().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1080.0), px(760.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(720.0), px(540.0))),
                app_id: Some("waytime-gui".to_string()),
                ..Default::default()
            },
            |window, cx| {
                let view = cx.new(|cx| WaytimeView::new(window, cx));
                view.update(cx, |this, cx| this.start_load(cx));
                view
            },
        )
        .expect("failed to open the waytime window");
        cx.activate(true);
    });
}
