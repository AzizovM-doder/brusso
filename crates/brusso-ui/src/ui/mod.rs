//! The GPUI window.

mod ai;
mod app;
mod app_view;
mod auth;
mod bruno;
mod code;
mod dialogs;
mod docs;
mod environments;
mod git;
mod icons;
mod mock;
mod multipart;
mod network;
mod new_request;
mod port;
mod request;
mod rows;
mod run_view;
mod schema;
mod secret_manager;
mod session;
mod settings;
mod terminal;
mod theme;
mod tools;
mod trace;
mod vars;

use std::path::PathBuf;

use gpui::Styled as _;
use gpui::{
    px, size, AppContext as _, Bounds, KeyBinding, WindowBounds, WindowDecorations, WindowOptions,
};
use gpui_component::{Root, TitleBar};

gpui::actions!(
    brusso,
    [
        SendRequest,
        SaveRequest,
        SaveAll,
        CloseTab,
        CloseAllTabs,
        ReopenTab,
        NextTab,
        PreviousTab,
        NewRequest,
        ToggleSidebar,
        ToggleOrientation,
        Prettify,
        SearchSidebar,
        EditEnvironments,
        Preferences,
        GlobalSearch,
        ZoomIn,
        ZoomOut,
        ZoomReset,
    ]
);

/// `Ctrl+1` to `Ctrl+9`.
#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = brusso, no_json)]
pub struct SelectTab(pub usize);

/// Bruno's shortcuts. `mod` stands for Ctrl, or Cmd on macOS.
fn key_bindings() -> Vec<KeyBinding> {
    let primary = if cfg!(target_os = "macos") {
        "cmd-"
    } else {
        "ctrl-"
    };
    // Bound once for the life of the program.
    let key = |keys: &str| -> &'static str { keys.replace("mod-", primary).leak() };
    // In the terminal these keys belong to the shell.
    const APP: Option<&str> = Some("!Terminal");
    let mut bindings = vec![
        KeyBinding::new(key("mod-enter"), SendRequest, APP),
        KeyBinding::new(key("mod-s"), SaveRequest, APP),
        KeyBinding::new(key("mod-shift-s"), SaveAll, APP),
        KeyBinding::new(key("mod-w"), CloseTab, APP),
        KeyBinding::new(key("mod-shift-w"), CloseAllTabs, APP),
        KeyBinding::new(key("mod-shift-t"), ReopenTab, APP),
        KeyBinding::new("ctrl-pagedown", NextTab, APP),
        KeyBinding::new("ctrl-pageup", PreviousTab, APP),
        KeyBinding::new(key("mod-n"), NewRequest, APP),
        KeyBinding::new(key("mod-\\"), ToggleSidebar, APP),
        KeyBinding::new(key("mod-j"), ToggleOrientation, APP),
        KeyBinding::new("alt-shift-f", Prettify, APP),
        KeyBinding::new(key("mod-shift-f"), SearchSidebar, APP),
        KeyBinding::new(key("mod-f"), SearchSidebar, APP),
        KeyBinding::new(key("mod-e"), EditEnvironments, APP),
        KeyBinding::new(key("mod-,"), Preferences, APP),
        KeyBinding::new(key("mod-k"), GlobalSearch, APP),
        KeyBinding::new(key("mod-="), ZoomIn, APP),
        KeyBinding::new(key("mod-+"), ZoomIn, APP),
        KeyBinding::new(key("mod--"), ZoomOut, APP),
        KeyBinding::new(key("mod-0"), ZoomReset, APP),
    ];
    for n in 1..=9 {
        bindings.push(KeyBinding::new(key(&format!("mod-{n}")), SelectTab(n), APP));
    }
    bindings
}

/// Opens the main window and runs until it is closed.
pub fn run(collection: Option<PathBuf>) {
    gpui_platform::application()
        .with_assets(icons::Icons)
        .run(move |cx| {
            gpui_component::init(cx);
            theme::load_fonts(cx);
            theme::apply(false, 100, cx);
            cx.bind_keys(key_bindings());
            cx.bind_keys(terminal::key_bindings());
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();

            let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(900.), px(560.))),
                app_id: Some("brusso".to_string()),
                // GNOME on Wayland draws no frame for an app, so Brusso has
                // its own title bar with the window buttons.
                window_decorations: Some(WindowDecorations::Client),
                ..TitleBar::window_options()
            };
            let opened = cx.open_window(options, |window, cx| {
                window.set_window_title("Brusso");
                let view = cx.new(|cx| app::BrussoApp::new(collection, window, cx));
                app::bind_actions(&view, window.window_handle(), cx);
                app::guard_close(&view, window, cx);
                cx.new(|cx| {
                    // Dialogs and menus take Bruno's text size too.
                    Root::new(view, window, cx).text_size(theme::r(theme::TEXT))
                })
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
