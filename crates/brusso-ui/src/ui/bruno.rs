//! Small pieces shaped like Bruno's: its buttons and its underlined tabs.

use std::rc::Rc;

use gpui::{
    div, prelude::FluentBuilder as _, App, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    ActiveTheme as _, Sizable as _,
};
use gpui_kit_assets::IconName;

use super::theme::{self, r};

/// Bruno's `sm` button: 12 px text with 12 px at the sides.
pub fn button(id: &'static str) -> Button {
    Button::new(id).xsmall().h(r(28.)).px(r(12.))
}

/// A square button that holds one icon.
pub fn icon_button(id: impl Into<gpui::ElementId>, icon: IconName) -> Button {
    Button::new(id).ghost().small().icon(icon)
}

/// One underlined tab: its name and the count or dot after it.
pub struct Tab {
    pub label: SharedString,
    pub mark: Option<SharedString>,
}

impl Tab {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Tab {
            label: label.into(),
            mark: None,
        }
    }
}

type Select = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// A row of Bruno's tabs. With `menu`, a button at the end lists them all, for
/// when the pane is too narrow to show every one.
pub fn tabs(
    id: &'static str,
    items: Vec<Tab>,
    selected: usize,
    menu: bool,
    cx: &App,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let dark = cx.theme().is_dark();
    let colors = theme::colors(dark);
    let on_select: Select = Rc::new(on_select);
    let names: Vec<SharedString> = items.iter().map(|tab| tab.label.clone()).collect();
    let row = h_flex()
        .id(id)
        .flex_1()
        .min_w_0()
        .overflow_x_scroll()
        .gap(r(19.2))
        .children(items.into_iter().enumerate().map(|(index, tab)| {
            let active = index == selected;
            let on_select = on_select.clone();
            h_flex()
                .id((id, index))
                .flex_shrink_0()
                .gap(r(4.))
                .h(r(30.))
                .items_center()
                .cursor_pointer()
                .border_b_2()
                .border_color(gpui::transparent_black())
                .text_size(r(theme::SMALL))
                .text_color(theme::hex(colors.faint))
                .hover(move |s| s.text_color(theme::hex(colors.foreground)))
                .when(active, |this| {
                    this.text_color(theme::hex(colors.foreground))
                        .border_color(theme::hex(colors.accent))
                })
                .child(tab.label)
                .children(tab.mark.map(|mark| {
                    div()
                        .pb(r(5.))
                        .text_size(r(theme::TINY))
                        .font_weight(FontWeight::MEDIUM)
                        .child(mark)
                }))
                .on_click(move |_, window, cx| on_select(index, window, cx))
        }));
    h_flex()
        .w_full()
        .gap(r(4.))
        .items_center()
        .child(row)
        .when(menu, |this| {
            this.child(
                Button::new(SharedString::from(format!("{id}-more")))
                    .ghost()
                    .xsmall()
                    .icon(IconName::ChevronsRight)
                    .dropdown_menu(move |mut menu, _, _| {
                        for (index, name) in names.iter().enumerate() {
                            let on_select = on_select.clone();
                            menu = menu.item(
                                PopupMenuItem::new(name.clone())
                                    .checked(index == selected)
                                    .on_click(move |_, window, cx| on_select(index, window, cx)),
                            );
                        }
                        menu
                    }),
            )
        })
}
