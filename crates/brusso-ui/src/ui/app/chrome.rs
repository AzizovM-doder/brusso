//! The window itself: title bar, the split with the sidebar, status bar.

use gpui::{
    div, prelude::FluentBuilder as _, Context, IntoElement, ParentElement as _, Render,
    Styled as _, Window,
};
use gpui_component::{
    button::ButtonVariants as _, h_flex, h_resizable, menu::DropdownMenu as _, resizable_panel,
    v_flex, v_resizable, ActiveTheme as _, TitleBar,
};

use brusso_run::config::ThemeChoice;

use super::{request_close, BrussoApp};
use crate::ui::{
    bruno,
    theme::{self, r},
};

impl BrussoApp {
    fn title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let name = self
            .collection
            .as_ref()
            .map_or("No collection".to_string(), |c| c.name.clone());
        let open: Vec<_> = self
            .collections
            .iter()
            .map(|c| (c.name.clone(), c.root.clone()))
            .collect();
        let current = self.root();
        let switcher = {
            let view = view.clone();
            bruno::button("switcher")
                .ghost()
                .dropdown_caret(true)
                .child(
                    div()
                        .max_w(r(180.))
                        .truncate()
                        .text_size(r(theme::TEXT))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(name),
                )
                .dropdown_menu(move |mut menu, _, _| {
                    for (name, path) in &open {
                        let this = view.clone();
                        let folder = path.clone();
                        menu = menu.item(
                            bruno::choice(
                                format!("{name}  —  {}", path.display()),
                                current.as_ref() == Some(path),
                            )
                            .on_click(move |_, _, cx| {
                                this.update(cx, |this, cx| this.open_collection(folder.clone(), cx))
                            }),
                        );
                    }
                    let (open, new) = (view.clone(), view.clone());
                    menu.item(
                        bruno::item("Open collection…").on_click(move |_, window, cx| {
                            open.update(cx, |this, cx| this.pick_folder(window, cx))
                        }),
                    )
                    .item(
                        bruno::item("New collection…").on_click(move |_, window, cx| {
                            new.update(cx, |this, cx| this.new_collection(window, cx))
                        }),
                    )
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
        let right = h_flex()
            .gap(r(2.))
            .pr(r(8.))
            .child(
                bruno::action(
                    "toggle-sidebar",
                    if hidden {
                        "sidebar-closed"
                    } else {
                        "sidebar-open"
                    },
                )
                .tooltip("Show or hide the sidebar (Ctrl+\\)")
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
                .tooltip("Response beside or below (Ctrl+J)")
                .on_click(cx.listener(|this, _, _, cx| this.toggle_orientation(cx))),
            );

        let close = view.clone();
        // The name sits in the middle of the window, whatever is beside it.
        let centre = h_flex()
            .absolute()
            .inset_0()
            .justify_center()
            .items_center()
            .gap(r(8.))
            .child(gpui::img("icons/logo.svg").size(r(18.)))
            .child(
                div()
                    .text_size(r(theme::TEXT))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme::hex(colors.foreground))
                    .child("Brusso"),
            );
        TitleBar::new()
            .h(r(36.))
            .relative()
            .bg(cx.theme().sidebar)
            .border_color(cx.theme().title_bar_border)
            .on_close_window(move |_, window, cx| request_close(&close, window, cx))
            .child(centre)
            .child(h_flex().gap(r(4.)).child(home).child(switcher))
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
                    .tooltip("Preferences (Ctrl+,)")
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
            .child(div().w(gpui::px(1.)).h(r(16.)).bg(muted).opacity(0.4))
            .child(concat!("v", env!("CARGO_PKG_VERSION")));
        h_flex()
            .h(r(24.))
            .flex_shrink_0()
            .px(r(16.))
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
            .child(self.title_bar(cx))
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
