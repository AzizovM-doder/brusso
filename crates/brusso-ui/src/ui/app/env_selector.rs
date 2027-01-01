//! Bruno's environment selector: a small button that opens a panel with the
//! collection's environments and the global ones, a search, and "Configure".

use gpui::{
    div, prelude::FluentBuilder as _, Anchor, Context, FontWeight, InteractiveElement as _,
    IntoElement, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Input,
    popover::Popover,
    v_flex, ActiveTheme as _, Sizable as _,
};

use super::BrussoApp;
use crate::ui::{
    icons::icon,
    theme::{self, r},
};

impl BrussoApp {
    pub(super) fn environment_selector(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = cx.theme().is_dark();
        let colors = theme::colors(dark);
        let session = self.session.read(cx);
        let selected = session.env_name.clone();
        let global = session.global().map(|g| g.name.clone());
        let globals: Vec<String> = session.globals.iter().map(|g| g.name.clone()).collect();
        let environments: Vec<String> = self
            .collection
            .iter()
            .flat_map(|c| c.environments.iter().map(|e| e.name.clone()))
            .collect();
        let muted = theme::hex(colors.muted);
        let text = theme::hex(colors.foreground);
        let none = selected.is_none() && global.is_none();

        let mut shown = h_flex()
            .gap(r(4.))
            .items_center()
            .text_size(r(theme::SMALL));
        if none {
            shown = shown.text_color(muted).child("No Environment");
        } else {
            shown = shown.text_color(text);
            if let Some(name) = &selected {
                shown = shown
                    .child(icon("database").size(r(14.)).text_color(muted))
                    .child(div().max_w(r(120.)).truncate().child(name.clone()));
            }
            if let Some(name) = &global {
                shown = shown
                    .when(selected.is_some(), |this| {
                        this.child(
                            div()
                                .w(gpui::px(1.))
                                .h(r(12.))
                                .mx(r(2.))
                                .bg(theme::hex(colors.border)),
                        )
                    })
                    .child(icon("world").size(r(14.)).text_color(muted))
                    .child(div().max_w(r(120.)).truncate().child(name.clone()));
            }
        }
        let trigger = Button::new("environment")
            .ghost()
            .xsmall()
            .h(r(24.))
            .p_0()
            .rounded(gpui::px(6.))
            .child(
                shown
                    .h(r(24.))
                    .pl(r(8.))
                    .pr(r(6.))
                    .rounded(r(6.))
                    .border_1()
                    .border_color(theme::hex(colors.input_border))
                    .when(none, |this| this.border_dashed())
                    .child(icon("caret-down").size(r(12.)).text_color(muted)),
            );

        let view = cx.entity();
        let on_global = self.env_global_tab;
        let search = self.env_search.clone();
        let filter = search.read(cx).value().trim().to_lowercase();
        Popover::new("environment-popover")
            .anchor(Anchor::TopRight)
            .open(self.env_open)
            .on_open_change({
                let view = view.clone();
                move |open, window, cx| {
                    let open = *open;
                    view.update(cx, |this, cx| {
                        this.env_open = open;
                        if open {
                            this.env_search
                                .update(cx, |input, cx| input.set_value("", window, cx));
                        }
                        cx.notify();
                    });
                }
            })
            .trigger(trigger)
            .p_0()
            .w(r(240.))
            .content(move |_, _, _| {
                let tab = |label: &'static str, mine: bool| {
                    let view = view.clone();
                    let active = mine == on_global;
                    div()
                        .id(label)
                        .py(r(6.))
                        .cursor_pointer()
                        .border_b_2()
                        .border_color(gpui::transparent_black())
                        .text_size(r(theme::SMALL))
                        .text_color(theme::hex(colors.faint))
                        .when(active, |this| {
                            this.text_color(text)
                                .border_color(theme::hex(colors.accent))
                        })
                        .child(label)
                        .on_click(move |_, _, cx| {
                            view.update(cx, |this, cx| {
                                this.env_global_tab = mine;
                                cx.notify();
                            })
                        })
                };
                let tabs = h_flex()
                    .px(r(12.))
                    .gap(r(16.))
                    .border_b_1()
                    .border_color(theme::hex(colors.border))
                    .child(tab("Collection", false))
                    .child(tab("Global", true));

                let (names, current) = if on_global {
                    (globals.clone(), global.clone())
                } else {
                    (environments.clone(), selected.clone())
                };
                let row = |key: usize, name: Option<String>| {
                    let view = view.clone();
                    let active = name == current;
                    let label = name.clone().unwrap_or_else(|| "No Environment".into());
                    let value = name.clone();
                    h_flex()
                        .id(("environment-row", key))
                        .h(r(28.))
                        .flex_shrink_0()
                        .px(r(10.))
                        .gap(r(8.))
                        .items_center()
                        .cursor_pointer()
                        .text_size(r(theme::TEXT))
                        .text_color(if value.is_none() { muted } else { text })
                        .when(active, |this| {
                            this.bg(theme::hex(colors.menu_hover))
                                .text_color(theme::hex(colors.accent_text))
                        })
                        .hover(|this| this.bg(theme::hex(colors.menu_hover)))
                        .child(
                            div()
                                .size(r(8.))
                                .flex_shrink_0()
                                .rounded_full()
                                .when(value.is_some(), |this| this.bg(muted).opacity(0.5)),
                        )
                        .child(div().min_w_0().truncate().child(label))
                        .on_click(move |_, _, cx| {
                            let value = value.clone();
                            view.update(cx, |this, cx| {
                                this.env_open = false;
                                if on_global {
                                    this.select_global(value, cx);
                                } else {
                                    this.select_environment_named(value, cx);
                                }
                                cx.notify();
                            })
                        })
                };

                let configure = {
                    let view = view.clone();
                    h_flex()
                        .id("environment-configure")
                        .h(r(32.))
                        .justify_center()
                        .items_center()
                        .gap(r(8.))
                        .cursor_pointer()
                        .border_t_1()
                        .border_color(theme::hex(colors.border))
                        .text_size(r(theme::TEXT))
                        .text_color(text)
                        .hover(|this| this.bg(theme::hex(colors.menu_hover)))
                        .child(icon("settings").size(r(16.)))
                        .child("Configure")
                        .on_click(move |_, window, cx| {
                            view.update(cx, |this, cx| {
                                this.env_open = false;
                                this.open_environments(window, cx)
                            })
                        })
                };

                let body = if names.is_empty() {
                    let view = view.clone();
                    v_flex()
                        .h(r(190.))
                        .px(r(16.))
                        .gap(r(8.))
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .text_size(r(theme::TEXT))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(text)
                                .child("Ready to get started?"),
                        )
                        .child(
                            div()
                                .text_center()
                                .text_size(r(theme::TINY))
                                .text_color(muted)
                                .child(if on_global {
                                    "Create your first global environment to use its variables everywhere."
                                } else {
                                    "Create your first environment to begin working with your collection."
                                }),
                        )
                        .child(
                            Button::new("environment-create")
                                .outline()
                                .small()
                                .w_full()
                                .label("Create")
                                .on_click(move |_, window, cx| {
                                    view.update(cx, |this, cx| {
                                        this.env_open = false;
                                        this.open_environments(window, cx)
                                    })
                                }),
                        )
                        .into_any_element()
                } else {
                    let found: Vec<String> = names
                        .into_iter()
                        .filter(|name| name.to_lowercase().contains(&filter))
                        .collect();
                    let nothing = found.is_empty();
                    v_flex()
                        .child(div().px(r(6.)).py(r(6.)).child(Input::new(&search).small()))
                        .child(
                            v_flex()
                                .id("environment-list")
                                .h(r(150.))
                                .overflow_y_scroll()
                                .child(row(0, None))
                                .children(
                                    found
                                        .into_iter()
                                        .enumerate()
                                        .map(|(i, name)| row(i + 1, Some(name))),
                                )
                                .when(nothing, |this| {
                                    this.child(
                                        div()
                                            .py(r(8.))
                                            .text_center()
                                            .text_size(r(theme::SMALL))
                                            .text_color(muted)
                                            .child("No results found"),
                                    )
                                }),
                        )
                        .into_any_element()
                };
                use gpui::IntoElement as _;
                v_flex().child(tabs).child(body).child(configure)
            })
    }
}
