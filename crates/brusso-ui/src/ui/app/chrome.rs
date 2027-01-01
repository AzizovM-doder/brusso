//! The window itself: title bar, the split with the sidebar, status bar.

use gpui::{div, Context, IntoElement, ParentElement as _, Render, Styled as _, Window};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex, h_resizable,
    menu::{DropdownMenu as _, PopupMenuItem},
    resizable_panel, v_flex, ActiveTheme as _, Sizable as _, TitleBar,
};
use gpui_kit_assets::IconName;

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
                            PopupMenuItem::new(format!("{name}  —  {}", path.display()))
                                .checked(current.as_ref() == Some(path))
                                .on_click(move |_, _, cx| {
                                    this.update(cx, |this, cx| {
                                        this.open_collection(folder.clone(), cx)
                                    })
                                }),
                        );
                    }
                    let (open, new) = (view.clone(), view.clone());
                    menu.item(PopupMenuItem::new("Open collection…").on_click(
                        move |_, window, cx| {
                            open.update(cx, |this, cx| this.pick_folder(window, cx))
                        },
                    ))
                    .item(
                        PopupMenuItem::new("New collection…").on_click(move |_, window, cx| {
                            new.update(cx, |this, cx| this.new_collection(window, cx))
                        }),
                    )
                })
        };
        let home = Button::new("home")
            .ghost()
            .small()
            .icon(IconName::House)
            .tooltip("Home")
            .on_click(cx.listener(|this, _, _, cx| {
                this.active = None;
                cx.notify();
            }));

        let settings = &self.session.read(cx).settings;
        let (vertical, hidden) = (settings.vertical, settings.sidebar_hidden);
        let dark = cx.theme().is_dark();
        let right = h_flex()
            .gap(r(2.))
            .pr_1()
            .child(
                Button::new("toggle-sidebar")
                    .ghost()
                    .small()
                    .icon(if hidden {
                        IconName::PanelLeftOpen
                    } else {
                        IconName::PanelLeftClose
                    })
                    .tooltip("Show or hide the sidebar (Ctrl+\\)")
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))),
            )
            .child(
                Button::new("toggle-orientation")
                    .ghost()
                    .small()
                    .icon(if vertical {
                        IconName::Columns2
                    } else {
                        IconName::Rows2
                    })
                    .tooltip("Response beside or below (Ctrl+J)")
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_orientation(cx))),
            )
            .child(
                Button::new("theme")
                    .ghost()
                    .small()
                    .icon(if dark { IconName::Sun } else { IconName::Moon })
                    .tooltip(if dark { "Light theme" } else { "Dark theme" })
                    .on_click(cx.listener(move |this, _, _, cx| this.set_dark(!dark, cx))),
            )
            .child(
                Button::new("preferences")
                    .ghost()
                    .small()
                    .icon(IconName::Settings)
                    .tooltip("Preferences (Ctrl+,)")
                    .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx))),
            );

        let close = view.clone();
        TitleBar::new()
            .h(r(36.))
            .bg(cx.theme().sidebar)
            .border_color(cx.theme().title_bar_border)
            .on_close_window(move |_, window, cx| request_close(&close, window, cx))
            .child(h_flex().gap_1().child(home).child(switcher))
            .child(
                div()
                    .text_size(r(theme::TEXT))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Brusso"),
            )
            .child(right)
    }

    fn status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme::colors(cx.theme().is_dark());
        h_flex()
            .h(r(24.))
            .flex_shrink_0()
            .px(r(16.))
            .gap(r(8.))
            .items_center()
            .bg(cx.theme().sidebar)
            .border_t_1()
            .border_color(theme::hex(colors.status_border))
            .text_size(r(theme::SMALL))
            .text_color(theme::hex(colors.status_text))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .children(self.message.clone()),
            )
            .child(concat!("v", env!("CARGO_PKG_VERSION")))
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
            .child(div().flex_1().min_h_0().child(body))
            .child(self.status_bar(cx))
    }
}
