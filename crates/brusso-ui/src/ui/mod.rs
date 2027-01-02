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
    px, size, AppContext as _, Bounds, KeyBinding, Menu, MenuItem, NoAction, OperatingSystem,
    OsAction, WindowBounds, WindowDecorations, WindowOptions,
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
        MoveTabLeft,
        MoveTabRight,
        ImportCollection,
        OpenInTerminal,
        OpenCollection,
        DeveloperTools,
        FullScreen,
        Minimize,
        CloseWindow,
        About,
        Documentation,
        Quit,
    ]
);

/// Where dialogs start: the user's own folder.
pub(crate) fn home_folder() -> Option<PathBuf> {
    ["HOME", "USERPROFILE"]
        .iter()
        .find_map(|name| std::env::var_os(name).filter(|v| !v.is_empty()))
        .map(PathBuf::from)
}

/// A shortcut as this system writes it: Cmd for Ctrl on macOS.
pub(crate) fn keys(text: &str) -> String {
    if cfg!(target_os = "macos") {
        text.replace("Ctrl", "Cmd")
    } else {
        text.to_string()
    }
}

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
    // No context: a shortcut must work when nothing has the focus, too.
    const APP: Option<&str> = None;
    let mut bindings = vec![
        KeyBinding::new(key("mod-enter"), SendRequest, APP),
        KeyBinding::new(key("mod-s"), SaveRequest, APP),
        KeyBinding::new(key("mod-shift-s"), SaveAll, APP),
        KeyBinding::new(key("mod-w"), CloseTab, APP),
        KeyBinding::new(key("mod-shift-w"), CloseAllTabs, APP),
        KeyBinding::new(key("mod-shift-t"), ReopenTab, APP),
        // Shift turns a bracket into a brace on most layouts.
        KeyBinding::new(key("mod-shift-]"), NextTab, APP),
        KeyBinding::new(key("mod-}"), NextTab, APP),
        KeyBinding::new(key("mod-shift-["), PreviousTab, APP),
        KeyBinding::new(key("mod-{"), PreviousTab, APP),
        KeyBinding::new(key("mod-]"), MoveTabRight, APP),
        KeyBinding::new(key("mod-["), MoveTabLeft, APP),
        KeyBinding::new(key("mod-o"), ImportCollection, APP),
        KeyBinding::new(key("mod-t"), OpenInTerminal, APP),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-q"
            } else {
                "ctrl-shift-q"
            },
            Quit,
            APP,
        ),
        KeyBinding::new(key("mod-n"), NewRequest, APP),
        KeyBinding::new(key("mod-\\"), ToggleSidebar, APP),
        KeyBinding::new(key("mod-j"), ToggleOrientation, APP),
        KeyBinding::new("alt-shift-f", Prettify, APP),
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

/// In the terminal the app's keys belong to the shell. Bound after them.
fn shell_keys(app: &[KeyBinding]) -> Vec<KeyBinding> {
    let os = if cfg!(target_os = "macos") {
        OperatingSystem::Mac
    } else {
        OperatingSystem::Linux
    };
    // On macOS the app's keys are Cmd ones, which no shell takes.
    app.iter()
        .filter(|binding| {
            !cfg!(target_os = "macos")
                || binding
                    .keystrokes()
                    .iter()
                    .all(|key| !key.inner().modifiers.platform)
        })
        .map(|binding| {
            let keys: Vec<String> = binding
                .keystrokes()
                .iter()
                .map(|key| key.inner().unparse(os))
                .collect();
            // Bound once for the life of the program.
            KeyBinding::new(keys.join(" ").leak(), NoAction {}, Some("Terminal"))
        })
        .collect()
}

/// macOS keeps the app's menu in its own bar, as Bruno does.
fn mac_menus() -> Vec<Menu> {
    use gpui_component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
    vec![
        Menu::new("Brusso").items([
            MenuItem::action("About Brusso", About),
            MenuItem::separator(),
            MenuItem::action("Preferences", Preferences),
            MenuItem::separator(),
            MenuItem::action("Quit", Quit),
        ]),
        Menu::new("Collection").items([MenuItem::action("Open Collection", OpenCollection)]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("View").items([
            MenuItem::action("Developer Tools", DeveloperTools),
            MenuItem::separator(),
            MenuItem::action("Actual Size", ZoomReset),
            MenuItem::action("Zoom In", ZoomIn),
            MenuItem::action("Zoom Out", ZoomOut),
            MenuItem::separator(),
            MenuItem::action("Full Screen", FullScreen),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Close", CloseWindow),
        ]),
        Menu::new("Help").items([MenuItem::action("Documentation", Documentation)]),
    ]
}

/// Opens the main window and runs until it is closed.
pub fn run(collection: Option<PathBuf>) {
    gpui_platform::application()
        .with_assets(icons::Icons)
        .run(move |cx| {
            gpui_component::init(cx);
            theme::load_fonts(cx);
            theme::apply(false, 100, cx);
            let app_keys = key_bindings();
            let shell = shell_keys(&app_keys);
            cx.bind_keys(app_keys);
            cx.bind_keys(shell);
            cx.bind_keys(terminal::key_bindings());
            if cfg!(target_os = "macos") {
                cx.set_menus(mac_menus());
            }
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

#[cfg(test)]
mod tests {
    use gpui::{KeyContext, Keymap, Keystroke};

    use super::{key_bindings, shell_keys};

    #[test]
    fn shortcuts_work_without_focus_and_stay_out_of_the_terminal() {
        let app = key_bindings();
        let shell = shell_keys(&app);
        let mut keymap = Keymap::default();
        keymap.add_bindings(app);
        keymap.add_bindings(shell);
        let primary = if cfg!(target_os = "macos") {
            "cmd-e"
        } else {
            "ctrl-e"
        };
        let keys = [Keystroke::parse(primary).unwrap()];
        let count = |stack: &[&str]| {
            let stack: Vec<KeyContext> = stack
                .iter()
                .map(|name| KeyContext::parse(name).unwrap())
                .collect();
            keymap.bindings_for_input(&keys, &stack).0.len()
        };
        assert_eq!(count(&[]), 1);
        assert_eq!(count(&["Input"]), 1);
        assert_eq!(count(&["Terminal"]), 0);
    }
}
