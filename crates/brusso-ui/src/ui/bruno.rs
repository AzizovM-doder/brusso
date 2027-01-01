//! Small pieces shaped like Bruno's: buttons, underlined tabs, menu lines,
//! dialogs and the open request tab.

use std::rc::Rc;

use gpui::{
    canvas, div, point, prelude::FluentBuilder as _, px, App, Bounds, FontWeight, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, PathBuilder, Pixels, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    dialog::Dialog,
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    ActiveTheme as _, Sizable as _, WindowExt as _,
};
use gpui_kit_assets::IconName;

use super::{
    icons::icon,
    theme::{self, r},
};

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
                                choice(name.clone(), index == selected)
                                    .on_click(move |_, window, cx| on_select(index, window, cx)),
                            );
                        }
                        menu
                    }),
            )
        })
}

/// The icon Bruno puts before a line of a menu, by what the line does.
fn menu_icon(label: &str) -> Option<&'static str> {
    let label = label.trim_end_matches('…');
    Some(match label {
        "New request" => "file-plus",
        "New folder" => "folder-plus",
        "New app" | "App" | "Edit and open" => "app-window",
        "Run collection" | "Run folder" => "run",
        "Send" => "send",
        "Rename" => "edit",
        "Duplicate" => "copy",
        "Delete" | "Clear response" => "trash",
        "Collection settings" | "Folder settings" | "Configure" => "settings",
        "Proxy and certificates" => "certificate",
        "Generate docs" => "book-open",
        "Mock server" => "server",
        "Secret manager" => "key",
        "Git" => "git",
        "Close collection" => "close",
        "New collection" => "plus",
        "Open collection" => "folder",
        "Clone repository" => "git",
        "Open what Bruno has" => "download",
        "Import" => "download",
        "Export collection" => "upload",
        "Search requests (Ctrl+K)" => "search",
        "History" => "history",
        "Cookies" => "cookie",
        "Collapse all folders" => "fold-up",
        "Expand all folders" => "fold-down",
        "Save selection as variable" => "variable",
        "Save response as example" | "Examples" => "bookmark",
        "Copy response" => "copy",
        "Save response to file" => "save",
        _ => return None,
    })
}

fn menu_line(label: SharedString, selected: bool) -> PopupMenuItem {
    PopupMenuItem::element(move |_, cx| {
        let dark = cx.theme().is_dark();
        let colors = theme::colors(dark);
        let lead = menu_icon(&label);
        let danger = lead == Some("trash");
        let text = if danger {
            theme::status_color(500, dark)
        } else if selected {
            theme::hex(colors.accent_text)
        } else {
            theme::hex(colors.foreground)
        };
        h_flex()
            .w_full()
            .min_w(r(140.))
            .gap(r(8.))
            .items_center()
            .text_size(r(theme::SMALL))
            .text_color(text)
            .children(lead.map(|name| {
                icon(name).size(r(16.)).text_color(if danger {
                    text
                } else {
                    theme::hex(colors.heading)
                })
            }))
            .child(div().flex_1().child(label.clone()))
    })
}

/// A line of a menu as Bruno draws it: small text, with its icon.
pub fn item(label: impl Into<SharedString>) -> PopupMenuItem {
    menu_line(label.into(), false)
}

/// One of several values; the chosen one takes the accent color.
pub fn choice(label: impl Into<SharedString>, selected: bool) -> PopupMenuItem {
    menu_line(label.into(), selected)
}

/// Bruno's dialog: a tinted bar with the title and the close button.
pub trait BrunoDialog {
    fn bruno(self, title: impl Into<SharedString>) -> Self;
}

impl BrunoDialog for Dialog {
    fn bruno(self, title: impl Into<SharedString>) -> Self {
        let title: SharedString = title.into();
        self.close_button(false)
            .w(px(500.))
            .margin_top(px(50.))
            .rounded(px(6.))
            .pt_0()
            .title(DialogHead { title })
    }
}

#[derive(gpui::IntoElement)]
struct DialogHead {
    title: SharedString,
}

impl gpui::RenderOnce for DialogHead {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = theme::colors(cx.theme().is_dark());
        h_flex()
            // Out to the edges of the dialog, past its side padding.
            .mx(px(-16.))
            .px(r(16.))
            .py(r(8.))
            .justify_between()
            .items_center()
            .rounded_t(px(5.))
            .bg(theme::hex(colors.dialog_head))
            .text_size(r(14.))
            .font_weight(FontWeight::NORMAL)
            .child(self.title)
            .child(
                Button::new("dialog-close")
                    .ghost()
                    .xsmall()
                    .icon(icon("close"))
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            )
    }
}

/// The corner radius of the curve where the open tab meets the page.
const EAR: f32 = 8.;

/// The curve at one side of the open request tab, as Bruno draws it: the page
/// colour flows into the tab, and the line under the tabs bends up around it.
pub fn tab_ear(left: bool, page: Hsla, line: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window: &mut Window, _| {
            // Drawn for the left side and mirrored for the right one.
            let at = |x: f32, y: f32| {
                let x = if left { x } else { EAR - x };
                bounds.origin + point(px(x), px(y))
            };
            let mut fill = PathBuilder::fill();
            fill.move_to(at(EAR, 0.));
            fill.line_to(at(EAR - 0.5, 2.));
            fill.curve_to(at(2., EAR - 0.5), at(EAR - 0.5, EAR - 0.5));
            fill.line_to(at(0., EAR));
            fill.line_to(at(EAR, EAR));
            fill.close();
            if let Ok(path) = fill.build() {
                window.paint_path(path, page);
            }
            let mut stroke = PathBuilder::stroke(px(1.));
            stroke.move_to(at(EAR - 0.5, 0.));
            stroke.line_to(at(EAR - 0.5, 2.));
            stroke.curve_to(at(2., EAR - 0.5), at(EAR - 0.5, EAR - 0.5));
            stroke.line_to(at(0., EAR - 0.5));
            if let Ok(path) = stroke.build() {
                window.paint_path(path, line);
            }
        },
    )
    .absolute()
    .bottom_0()
    .size(px(EAR))
    .map(|this| {
        if left {
            this.left(px(-EAR))
        } else {
            this.right(px(-EAR))
        }
    })
}
