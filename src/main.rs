mod app_color;
mod app_list;
mod chart;
mod data;
mod date_picker;
mod format;
mod model;
mod period_selector;
mod theme;
mod view;

use std::borrow::Cow;

use gpui::{
    App, Application, AssetSource, Bounds, SharedString, TitlebarOptions, WindowBounds,
    WindowOptions, prelude::*, px, size,
};

use view::WaytimeView;

const ICON_PATH: &str = "icons/waytime-gui.svg";
const ICON_BYTES: &[u8] = include_bytes!("../assets/waytime-gui.svg");
const REFRESH_ICON_PATH: &str = "icons/refresh.svg";
const REFRESH_ICON_BYTES: &[u8] = include_bytes!("../assets/icons/refresh.svg");
const EDIT_ICON_PATH: &str = "icons/edit.svg";
const EDIT_ICON_BYTES: &[u8] = include_bytes!("../assets/icons/edit.svg");
const CALENDAR_ICON_PATH: &str = "icons/calendar.svg";
const CALENDAR_ICON_BYTES: &[u8] = include_bytes!("../assets/icons/calendar.svg");

/// Serves the embedded assets to `img()`/`svg()` elements. The multicolored
/// project icon (`assets/waytime-gui.svg`) goes through `img()` because
/// GPUI's `svg()` element would tint it to a single color; the monochrome
/// navbar icons under `assets/icons/` are meant to be tinted that way.
struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        match path {
            ICON_PATH => Ok(Some(Cow::Borrowed(ICON_BYTES))),
            REFRESH_ICON_PATH => Ok(Some(Cow::Borrowed(REFRESH_ICON_BYTES))),
            EDIT_ICON_PATH => Ok(Some(Cow::Borrowed(EDIT_ICON_BYTES))),
            CALENDAR_ICON_PATH => Ok(Some(Cow::Borrowed(CALENDAR_ICON_BYTES))),
            _ => Ok(None),
        }
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let _ = path;
        Ok(vec![
            SharedString::new_static(ICON_PATH),
            SharedString::new_static(REFRESH_ICON_PATH),
            SharedString::new_static(EDIT_ICON_PATH),
            SharedString::new_static(CALENDAR_ICON_PATH),
        ])
    }
}

fn main() {
    Application::new().with_assets(Assets).run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1080.0), px(760.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(720.0), px(540.0))),
                app_id: Some("waytime-gui".to_string()),
                titlebar: Some(TitlebarOptions {
                    title: Some("Waytime".into()),
                    ..Default::default()
                }),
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
