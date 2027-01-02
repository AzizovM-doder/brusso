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

/// Bruno's `ActionIcon`: a 24 px square with a 16 px icon that lights up.
pub fn action(id: impl Into<gpui::ElementId>, name: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .xsmall()
        .h(r(24.))
        .w(r(24.))
        .child(icon(name).size(r(16.)))
}

/// The smaller `ActionIcon` of the sidebar's header: 20 px with a 14 px icon.
pub fn action_small(id: impl Into<gpui::ElementId>, name: &'static str) -> Button {
    Button::new(id)
        .ghost()
        .xsmall()
        .h(r(22.))
        .w(r(22.))
        .child(icon(name).size(r(14.)))
}

/// A button of the status bar: its icon and what it opens.
pub fn status_button(id: &'static str, name: &'static str, label: &'static str) -> Button {
    Button::new(id).ghost().xsmall().h(r(20.)).px(r(4.)).child(
        h_flex()
            .gap(r(4.))
            .text_size(r(theme::SMALL))
            .child(icon(name).size(r(16.)))
            .child(label),
    )
}

/// What follows a tab's name: a count, or a dot for "has something".
pub enum Mark {
    Dot,
    Count(SharedString),
}

/// One underlined tab: its name and the count or dot after it.
pub struct Tab {
    pub label: SharedString,
    pub mark: Option<Mark>,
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

/// The space between two tabs, and what the "more" button takes.
const TAB_GAP: f32 = 19.2;
const TAB_MORE: f32 = 48.;

/// Which tabs fit in `room` pixels. The open one is always kept.
fn fitting(widths: &[f32], selected: usize, room: f32, gap: f32, more: f32) -> Vec<usize> {
    let all: f32 = widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32;
    if all <= room + 0.5 || widths.is_empty() {
        return (0..widths.len()).collect();
    }
    let kept = widths.get(selected).copied().unwrap_or(0.);
    let mut used = kept + more;
    let mut shown = Vec::new();
    for (index, width) in widths.iter().enumerate() {
        if index == selected {
            shown.push(index);
            continue;
        }
        if used + width + gap > room {
            // Nothing after this one is shown either, except the open one.
            if selected > index {
                shown.push(selected);
            }
            break;
        }
        used += width + gap;
        shown.push(index);
    }
    shown
}

/// A row of Bruno's tabs. Those that do not fit leave the row and are listed
/// behind the button at its end.
pub fn tabs(
    id: &'static str,
    items: Vec<Tab>,
    selected: usize,
    window: &mut Window,
    cx: &mut App,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let dark = cx.theme().is_dark();
    let colors = theme::colors(dark);
    let on_select: Select = Rc::new(on_select);
    let names: Vec<SharedString> = items.iter().map(|tab| tab.label.clone()).collect();

    // The row's width is known only once it is drawn: it is kept for the next
    // frame, which is asked for when it changes.
    let room = window.use_keyed_state(SharedString::from(format!("{id}-room")), cx, |_, _| 0f32);
    let px_of = |css: f32, window: &Window| f32::from(r(css).to_pixels(window.rem_size()));
    let width_of = |text: &SharedString, size: f32, window: &Window| {
        if text.is_empty() {
            return 0.;
        }
        let size = px(px_of(size, window));
        let run = gpui::TextRun {
            len: text.len(),
            font: gpui::font(cx.theme().font_family.clone()),
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        f32::from(
            window
                .text_system()
                .shape_line(text.clone(), size, &[run], None)
                .width,
        )
    };
    let widths: Vec<f32> = items
        .iter()
        .map(|tab| {
            let mark = match &tab.mark {
                Some(Mark::Dot) => px_of(4. + 4., window),
                Some(Mark::Count(text)) => px_of(4., window) + width_of(text, theme::TINY, window),
                None => 0.,
            };
            width_of(&tab.label, theme::SMALL, window) + mark
        })
        .collect();
    let available = *room.read(cx);
    let shown = if available > 0. {
        fitting(
            &widths,
            selected,
            available,
            px_of(TAB_GAP, window),
            px_of(TAB_MORE + 4., window),
        )
    } else {
        (0..widths.len()).collect()
    };
    let hidden: Vec<(usize, SharedString)> = names
        .into_iter()
        .enumerate()
        .filter(|(index, _)| !shown.contains(index))
        .collect();

    // The button for the hidden tabs follows the last one, as Bruno's does.
    let row = h_flex()
        .id(id)
        .min_w_0()
        .overflow_hidden()
        .gap(r(TAB_GAP))
        .children(
            items
                .into_iter()
                .enumerate()
                .filter(|(index, _)| shown.contains(index))
                .map(|(index, tab)| {
                    let active = index == selected;
                    let on_select = on_select.clone();
                    h_flex()
                        .id((id, index))
                        .flex_shrink_0()
                        .gap(r(4.))
                        .h(r(32.))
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
                            match mark {
                                Mark::Dot => div()
                                    .mb(r(6.))
                                    .size(r(4.))
                                    .rounded_full()
                                    .bg(theme::hex(colors.foreground))
                                    .opacity(0.8)
                                    .into_any_element(),
                                Mark::Count(text) => div()
                                    .pb(r(6.))
                                    .text_size(r(theme::TINY - 1.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(text)
                                    .into_any_element(),
                            }
                        }))
                        .on_click(move |_, window, cx| on_select(index, window, cx))
                }),
        );
    let measure = canvas(
        move |bounds, window, cx| {
            let width = f32::from(bounds.size.width);
            if (*room.read(cx) - width).abs() > 0.5 {
                room.update(cx, |room, cx| {
                    *room = width;
                    cx.notify();
                });
                window.refresh();
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
    .size_full();
    let overflowing = !hidden.is_empty();
    h_flex()
        .relative()
        .w_full()
        .gap(r(4.))
        .items_center()
        .child(measure)
        .child(row)
        .when(overflowing, |this| {
            this.child(
                Button::new(SharedString::from(format!("{id}-more")))
                    .ghost()
                    .xsmall()
                    .icon(IconName::ChevronsRight)
                    .dropdown_menu(move |mut menu, _, _| {
                        for (index, name) in hidden.iter() {
                            let (index, on_select) = (*index, on_select.clone());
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
        "Run collection" | "Run folder" | "Run" => "player-play",
        "Send" => "send",
        "Rename" => "edit",
        "Duplicate" | "Clone" | "Copy" => "copy",
        "Paste" => "clipboard",
        "Generate code" => "code",
        "Show in folder" => "folder",
        "Collapse" => "fold-up",
        "Delete" | "Clear response" => "trash",
        "Remove" => "close",
        "Share" => "share",
        "Close all" => "square-x",
        "Sort A-Z" => "sort-a-z",
        "Open in Terminal" => "terminal-2",
        "Save all" => "checks",
        "Light" => "sun",
        "Dark" => "moon",
        "System" => "device-desktop",
        "Collection settings" | "Settings" | "Configure" => "settings",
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

/// A line with no icon and its shortcut at the end, as in the app menu.
pub fn plain_item(label: &'static str, shortcut: &'static str) -> PopupMenuItem {
    PopupMenuItem::element(move |_, cx| {
        let colors = theme::colors(cx.theme().is_dark());
        h_flex()
            .w_full()
            .min_w(r(150.))
            .gap(r(24.))
            .justify_between()
            .text_size(r(theme::SMALL))
            .child(label)
            .child(div().text_color(theme::hex(colors.faint)).child(shortcut))
    })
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

#[cfg(test)]
mod tests {
    use super::fitting;

    #[test]
    fn every_tab_shows_when_there_is_room() {
        assert_eq!(fitting(&[40.; 3], 0, 200., 10., 20.), vec![0, 1, 2]);
    }

    #[test]
    fn the_last_tabs_leave_but_never_the_open_one() {
        assert_eq!(fitting(&[40.; 5], 0, 150., 10., 20.), vec![0, 1]);
        assert_eq!(fitting(&[40.; 5], 4, 150., 10., 20.), vec![0, 4]);
    }
}
