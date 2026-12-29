//! The GPUI window.

mod app;
mod multipart;
mod request;
mod rows;
mod theme;

use std::path::PathBuf;

use gpui::{px, size, AppContext as _, Bounds, KeyBinding, WindowBounds, WindowOptions};
use gpui_component::Root;

gpui::actions!(brusso, [SendRequest, SaveRequest]);

/// Opens the main window and runs until it is closed.
pub fn run(collection: Option<PathBuf>) {
    gpui_platform::application()
        .with_assets(gpui_kit_assets::Assets)
        .run(move |cx| {
            gpui_component::init(cx);
            theme::apply(false, cx);
            let (send, save) = if cfg!(target_os = "macos") {
                ("cmd-enter", "cmd-s")
            } else {
                ("ctrl-enter", "ctrl-s")
            };
            cx.bind_keys([
                KeyBinding::new(send, SendRequest, None),
                KeyBinding::new(save, SaveRequest, None),
            ]);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(960.), px(600.))),
                app_id: Some("brusso".to_string()),
                ..Default::default()
            };
            let opened = cx.open_window(options, |window, cx| {
                window.set_window_title("Brusso");
                let view = cx.new(|cx| app::BrussoApp::new(collection, window, cx));
                app::bind_actions(&view, window.window_handle(), cx);
                app::guard_close(&view, window, cx);
                cx.new(|cx| Root::new(view, window, cx))
            });
            cx.spawn(async move |cx| {
                if let Err(error) = opened.await {
                    eprintln!("brusso: cannot open a window: {error}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
            cx.activate(true);
        });
}
