//! The window itself: title bar, the split with the sidebar, status bar.

use gpui::{
    div, prelude::FluentBuilder as _, Context, Decorations, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Window, WindowControlArea,
};
use gpui_component::{
    button::ButtonVariants as _,
    h_flex, h_resizable,
    input::{Copy, Cut, Paste, Redo, SelectAll, Undo},
    menu::DropdownMenu as _,
    resizable_panel, v_flex, v_resizable, ActiveTheme as _, TitleBar,
};

use brusso_run::config::ThemeChoice;

use super::{request_close, BrussoApp};
use crate::ui::{
    bruno,
    icons::icon,
    keys,
    theme::{self, r},
};

impl BrussoApp {
    /// Bruno's menu button at the left of the title bar.
    fn app_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        bruno::action("app-menu", "menu-2")
            .tooltip("Menu")
            .dropdown_menu(move |menu, window, cx| {
                // The edit actions belong to what was in use before the menu.
                let before = window.focused(cx);
                let file = view.clone();
                let seen = view.clone();
                let help = view.clone();
                menu.submenu("File", window, cx, move |menu, _, _| {
                    let (open, settings, quit) = (file.clone(), file.clone(), file.clone());
                    menu.item(bruno::plain_item("Open Collection", "").on_click(
                        move |_, window, cx| {
                            open.update(cx, |this, cx| this.pick_folder(window, cx))
                        },
                    ))
                    .separator()
                    .item(bruno::plain_item("Preferences", "Ctrl+,").on_click(
                        move |_, window, cx| {
                            settings.update(cx, |this, cx| this.open_settings(window, cx))
                        },
                    ))
                    .separator()
                    .item(
                        bruno::plain_item("Quit", "Ctrl+Shift+Q")
                            .on_click(move |_, window, cx| request_close(&quit, window, cx)),
                    )
                })
                .submenu("Edit", window, cx, move |mut menu, _, _| {
                    if let Some(before) = before.clone() {
                        menu = menu.action_context(before);
                    }
                    menu.item(bruno::plain_item("Undo", "Ctrl+Z").action(Box::new(Undo)))
                        .item(bruno::plain_item("Redo", "Ctrl+Y").action(Box::new(Redo)))
                        .separator()
                        .item(bruno::plain_item("Cut", "Ctrl+X").action(Box::new(Cut)))
                        .item(bruno::plain_item("Copy", "Ctrl+C").action(Box::new(Copy)))
                        .item(bruno::plain_item("Paste", "Ctrl+V").action(Box::new(Paste)))
                        .separator()
                        .item(bruno::plain_item("Select All", "Ctrl+A").action(Box::new(SelectAll)))
                })
                .submenu("View", window, cx, move |menu, _, _| {
                    let tools = seen.clone();
                    let (reset, bigger, smaller) = (seen.clone(), seen.clone(), seen.clone());
                    menu.item(
                        bruno::plain_item("Developer Tools", "").on_click(move |_, _, cx| {
                            tools.update(cx, |this, cx| this.toggle_devtools(cx))
                        }),
                    )
                    .separator()
                    .item(bruno::plain_item("Reset Zoom", "Ctrl+0").on_click(
                        move |_, window, cx| reset.update(cx, |this, cx| this.zoom(0, window, cx)),
                    ))
                    .item(
                        bruno::plain_item("Zoom In", "Ctrl++").on_click(move |_, window, cx| {
                            bigger.update(cx, |this, cx| this.zoom(1, window, cx))
                        }),
                    )
                    .item(
                        bruno::plain_item("Zoom Out", "Ctrl+-").on_click(move |_, window, cx| {
                            smaller.update(cx, |this, cx| this.zoom(-1, window, cx))
                        }),
                    )
                    .separator()
                    .item(
                        bruno::plain_item("Full Screen", "F11")
                            .on_click(|_, window, _| window.toggle_fullscreen()),
                    )
                })
                .submenu("Help", window, cx, move |menu, _, _| {
                    let about = help.clone();
                    menu.item(
                        bruno::plain_item("About Brusso", "")
                            .on_click(move |_, _, cx| about.update(cx, |this, cx| this.about(cx))),
                    )
                    .item(bruno::plain_item("Documentation", "").on_click(|_, _, cx| {
                        cx.open_url("https://github.com/AzizovM-doder/brusso#readme")
                    }))
                })
            })
    }

    fn title_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        // Brusso has one workspace: this is where collections are opened.
        let switcher = {
            let view = view.clone();
            bruno::button("switcher")
                .ghost()
                .px(r(8.))
                .child(
                    h_flex()
                        .gap(r(6.))
                        .items_center()
                        .child(
                            div()
                                .text_size(r(theme::TEXT))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .child("My Workspace"),
                        )
                        .child(icon("chevron-down").size(r(14.))),
                )
                .dropdown_menu(move |menu, _, _| {
                    let (open, new, import) = (view.clone(), view.clone(), view.clone());
                    menu.item(bruno::choice("My Workspace", true))
                        .separator()
                        .item(
                            bruno::item("New collection…").on_click(move |_, window, cx| {
                                new.update(cx, |this, cx| this.new_collection(window, cx))
                            }),
                        )
                        .item(
                            bruno::item("Open collection…").on_click(move |_, window, cx| {
                                open.update(cx, |this, cx| this.pick_folder(window, cx))
                            }),
                        )
                        .item(bruno::item("Import…").on_click(move |_, window, cx| {
                            import.update(cx, |this, cx| this.import_file(window, cx))
                        }))
                })
        };
        let colors = theme::colors(cx.theme().is_dark());
        let home = bruno::action("home", "home-2")
            .tooltip("Home")
            .on_click(cx.listener(|this, _, _, cx| {
                this.active = None;
                cx.notify();
            }));

        let settings = &self.session.read(cx).settings;
        let (vertical, hidden) = (settings.vertical, settings.sidebar_hidden);
        // Windows, and GNOME on Wayland, draw no frame around Brusso, so it
        // draws Bruno's three buttons.
        let frameless = cfg!(target_os = "windows")
            || matches!(window.window_decorations(), Decorations::Client { .. });
        let close = view.clone();
        let control = |id: &'static str, name: &'static str| {
            bruno::action(id, name)
                .w(r(46.))
                .h(r(36.))
                .rounded(gpui::px(0.))
        };
        let right = h_flex()
            .gap(r(4.))
            .items_center()
            .child(
                bruno::action(
                    "toggle-sidebar",
                    if hidden {
                        "sidebar-closed"
                    } else {
                        "sidebar-open"
                    },
                )
                .tooltip(keys("Show or hide the sidebar (Ctrl+\\)"))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))),
            )
            .child(
                bruno::action(
                    "toggle-devtools",
                    if self.devtools.open {
                        "bottombar-open"
                    } else {
                        "bottombar-closed"
                    },
                )
                .tooltip("Show or hide Dev Tools")
                .on_click(cx.listener(|this, _, _, cx| this.toggle_devtools(cx))),
            )
            .child(
                bruno::action(
                    "toggle-orientation",
                    if vertical {
                        "layout-columns"
                    } else {
                        "layout-rows"
                    },
                )
                .tooltip(keys("Response beside or below (Ctrl+J)"))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_orientation(cx))),
            )
            .map(|row| {
                if !frameless {
                    return row.pr(r(8.));
                }
                // Windows asks where each button is, and presses it itself.
                let part = |area, button| div().window_control_area(area).occlude().child(button);
                row.child(
                    h_flex()
                        .ml(r(6.))
                        .child(part(
                            WindowControlArea::Min,
                            control("window-min", "minus")
                                .on_click(|_, window, _| window.minimize_window()),
                        ))
                        .child(part(
                            WindowControlArea::Max,
                            control("window-max", "square")
                                .on_click(|_, window, _| window.zoom_window()),
                        ))
                        .child(part(
                            WindowControlArea::Close,
                            control("window-shut", "x")
                                .on_click(move |_, window, cx| request_close(&close, window, cx)),
                        )),
                )
            });

        // The name sits in the middle of the window, whatever is beside it.
        let centre = h_flex()
            .absolute()
            .inset_0()
            .justify_center()
            .items_center()
            .gap(r(6.))
            .child(gpui::img("icons/logo.svg").size(r(18.)))
            .child(
                div()
                    .text_size(r(theme::TEXT))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme::hex(colors.foreground))
                    .child("Brusso"),
            );
        // The traffic lights of macOS sit at the left, and its menu is in the
        // system's own bar.
        let mac = cfg!(target_os = "macos");
        TitleBar::new()
            .h(r(37.))
            .pl(if mac && !window.is_fullscreen() {
                gpui::px(80.)
            } else {
                gpui::rems(0.5).to_pixels(window.rem_size())
            })
            .window_controls(false)
            .relative()
            .bg(cx.theme().sidebar)
            .border_color(theme::hex(colors.sidebar_line))
            .child(centre)
            .child(
                h_flex()
                    .gap(r(4.))
                    .items_center()
                    .when(!mac, |row| row.child(self.app_menu(cx)))
                    .child(home)
                    .child(switcher),
            )
            .child(right)
    }

    fn status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let colors = theme::colors(cx.theme().is_dark());
        let muted = theme::hex(colors.status_text);
        let chosen = self.session.read(cx).settings.theme;
        let theme_menu = bruno::action("theme", "palette")
            .tooltip("Theme")
            .dropdown_menu(move |mut menu, _, _| {
                for (label, wanted) in [
                    ("Light", ThemeChoice::Light),
                    ("Dark", ThemeChoice::Dark),
                    ("System", ThemeChoice::System),
                ] {
                    let this = view.clone();
                    menu = menu.item(bruno::choice(label, wanted == chosen).on_click(
                        move |_, window, cx| {
                            this.update(cx, |this, cx| this.set_theme(wanted, window, cx))
                        },
                    ));
                }
                menu
            });
        let left = h_flex()
            .gap(r(2.))
            .child(
                bruno::action("preferences", "settings")
                    .tooltip(keys("Preferences (Ctrl+,)"))
                    .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx))),
            )
            .child(theme_menu)
            .child(
                bruno::action("github", "github")
                    .tooltip("Brusso on GitHub")
                    .on_click(|_, _, cx| cx.open_url("https://github.com/AzizovM-doder/brusso")),
            );
        let errors = self.session.read(cx).trace.errors();
        let right = h_flex()
            .gap(r(12.))
            .items_center()
            .child(
                bruno::status_button("status-search", "search", "Search")
                    .on_click(cx.listener(|this, _, window, cx| this.open_search(window, cx))),
            )
            .child(
                bruno::status_button("status-cookies", "cookie", "Cookies")
                    .on_click(cx.listener(|this, _, window, cx| this.open_cookies(window, cx))),
            )
            .child(
                bruno::status_button("status-devtools", "tool", "Dev Tools")
                    .when(errors > 0, |this| {
                        this.child(
                            div()
                                .ml(r(4.))
                                .px(r(4.))
                                .rounded(r(6.))
                                .bg(theme::variable_color(false, cx.theme().is_dark()))
                                .text_color(gpui::white())
                                .child(errors.to_string()),
                        )
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_devtools(cx))),
            )
            .child(
                div()
                    .ml(r(19.))
                    .child(concat!("v", env!("CARGO_PKG_VERSION"))),
            );
        h_flex()
            .h(r(24.))
            .flex_shrink_0()
            .pl(r(16.))
            .pr(r(34.))
            .pt(gpui::px(1.))
            .gap(r(12.))
            .items_center()
            .bg(cx.theme().sidebar)
            .border_t_1()
            .border_color(theme::hex(colors.status_border))
            .text_size(r(theme::SMALL))
            .text_color(muted)
            .child(left)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .children(self.message.clone()),
            )
            .child(right)
    }
}

impl Render for BrussoApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Bruno's sidebar: 250 px, between 220 and 600, at the zoom in use.
        let rem = window.rem_size();
        let px_of = |css: f32| r(css).to_pixels(rem);
        let hidden = self.session.read(cx).settings.sidebar_hidden;
        let body = if hidden {
            self.main_area(cx).into_any_element()
        } else {
            h_resizable("main")
                .child(
                    resizable_panel()
                        .size(px_of(250.))
                        .size_range(px_of(220.)..px_of(600.))
                        .child(self.sidebar(cx)),
                )
                .child(resizable_panel().child(self.main_area(cx)))
                .into_any_element()
        };
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .font_family(cx.theme().font_family.clone())
            .text_size(r(theme::TEXT))
            .child(self.title_bar(window, cx))
            .child(div().flex_1().min_h_0().child(if self.devtools.open {
                v_resizable("devtools-split")
                    .child(resizable_panel().child(body))
                    .child(
                        resizable_panel()
                            .size(px_of(300.))
                            .size_range(px_of(150.)..px_of(700.))
                            .child(self.devtools_panel(cx)),
                    )
                    .into_any_element()
            } else {
                body
            }))
            .child(self.status_bar(cx))
    }
}
