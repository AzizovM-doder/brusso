//! Right of the sidebar: the collection bar, the tabs and the open view.

use gpui::{
    div, prelude::FluentBuilder as _, Context, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::DropdownMenu as _,
    v_flex, ActiveTheme as _, Icon, Sizable as _,
};
use gpui_kit_assets::IconName;

use super::{sidebar::badge, BrussoApp, Command, TabKey};
use crate::ui::{
    bruno,
    request::FileKind,
    theme::{self, r},
};

/// What the keys do, shown while nothing is open.
const SHORTCUTS: [(&str, &str); 8] = [
    ("New request", "Ctrl+N"),
    ("Send request", "Ctrl+Enter"),
    ("Save", "Ctrl+S"),
    ("Edit environments", "Ctrl+E"),
    ("Search collections", "Ctrl+F"),
    ("Search requests", "Ctrl+K"),
    ("Close tab", "Ctrl+W"),
    ("Response beside or below", "Ctrl+J"),
];

impl BrussoApp {
    fn environment_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let selected = self.session.read(cx).env_name.clone();
        let environments: Vec<String> = self
            .collection
            .iter()
            .flat_map(|c| c.environments.iter().map(|e| e.name.clone()))
            .collect();
        let mut label = selected
            .clone()
            .unwrap_or_else(|| "No Environment".to_string());
        let session = self.session.read(cx);
        let globals: Vec<String> = session.globals.iter().map(|g| g.name.clone()).collect();
        let global = session.global().map(|g| g.name.clone());
        if let Some(global) = &global {
            label = format!("{label} · {global}");
        }
        bruno::button("environment")
            .outline()
            .dropdown_caret(true)
            .label(label)
            .dropdown_menu(move |mut menu, _, _| {
                let choices = std::iter::once((None, None)).chain(
                    environments
                        .iter()
                        .enumerate()
                        .map(|(i, name)| (Some(i), Some(name.clone()))),
                );
                for (index, name) in choices {
                    let this = view.clone();
                    let checked = selected == name;
                    menu = menu.item(
                        bruno::choice(name.unwrap_or_else(|| "No Environment".into()), checked)
                            .on_click(move |_, _, cx| {
                                this.update(cx, |this, cx| this.select_environment(index, cx))
                            }),
                    );
                }
                if !globals.is_empty() {
                    menu = menu.separator().label("Global environment");
                    for name in std::iter::once(None).chain(globals.iter().cloned().map(Some)) {
                        let this = view.clone();
                        let checked = global == name;
                        menu = menu.item(
                            bruno::choice(name.clone().unwrap_or_else(|| "None".into()), checked)
                                .on_click(move |_, _, cx| {
                                    let name = name.clone();
                                    this.update(cx, |this, cx| this.select_global(name, cx))
                                }),
                        );
                    }
                }
                let this = view.clone();
                menu.separator()
                    .item(bruno::item("Configure…").on_click(move |_, window, cx| {
                        this.update(cx, |this, cx| this.open_environments(window, cx))
                    }))
            })
    }

    /// The collection's name with what can be done with it.
    fn collection_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let name = self
            .collection
            .as_ref()
            .map(|c| c.name.clone())
            .unwrap_or_default();
        h_flex()
            .h(r(44.))
            .flex_shrink_0()
            .px(r(16.))
            .gap(r(6.))
            .items_center()
            .child(Icon::new(IconName::Box).size_4().text_color(muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .pl(r(4.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(name),
            )
            .child(
                bruno::icon_button("runner", IconName::Play)
                    .tooltip("Run the collection")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_runner(None, window, cx)),
                    ),
            )
            .child(
                bruno::icon_button("environments", IconName::Eye)
                    .tooltip("Environments (Ctrl+E)")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_environments(window, cx)),
                    ),
            )
            .child(
                bruno::icon_button("collection-settings", IconName::Settings2)
                    .tooltip("Collection settings")
                    .on_click(cx.listener(|this, _, window, cx| {
                        if let Some(root) = this.root() {
                            this.command(Command::Settings, root, window, cx);
                        }
                    })),
            )
            .child(self.environment_menu(cx))
    }

    fn tab_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = cx.theme().is_dark();
        let colors = theme::colors(dark);
        let background = cx.theme().background;
        let line = theme::hex(colors.tab_line);
        let resting = theme::hex(colors.tab);
        let icon = theme::hex(colors.icon);
        let draft = theme::hex(colors.draft);
        let tabs = self.tabs.iter().enumerate().map(|(index, tab)| {
            let active = self.active.as_ref() == Some(tab);
            let (method, name, edited) = match tab {
                TabKey::File(path) => match self.panels.get(path) {
                    Some(panel) => {
                        let panel = panel.read(cx);
                        let method = (panel.kind() == FileKind::Request)
                            .then(|| panel.method())
                            .flatten();
                        (method, panel.name(), panel.is_edited())
                    }
                    None => (None, String::new(), false),
                },
                TabKey::Environments => (
                    None,
                    "Environments".to_string(),
                    self.environments
                        .as_ref()
                        .is_some_and(|e| e.read(cx).is_edited()),
                ),
                TabKey::Runner => (None, "Runner".to_string(), false),
                TabKey::App(path) => match self.apps.get(path) {
                    Some(app) => {
                        let app = app.read(cx);
                        (Some("APP".to_string()), app.name(), app.is_edited(cx))
                    }
                    None => (None, String::new(), false),
                },
            };
            let (open, close, middle) = (tab.clone(), tab.clone(), tab.clone());
            h_flex()
                .id(("tab", index))
                .group("request-tab")
                .flex_shrink_0()
                .min_w(r(80.))
                .max_w(r(180.))
                .px(r(8.))
                .gap(r(4.))
                .items_center()
                .cursor_pointer()
                .border_1()
                .map(|this| {
                    if active {
                        // Open tabs join the page below, over the line.
                        this.h(r(38.))
                            .pb(r(4.))
                            .bg(background)
                            .border_color(line)
                            .border_b_0()
                            .rounded_t(r(8.))
                            .relative()
                            .child(bruno::tab_ear(true, background, line))
                            .child(bruno::tab_ear(false, background, line))
                    } else {
                        this.h(r(32.))
                            .mb(r(4.))
                            .bg(resting)
                            .border_color(gpui::transparent_black())
                            .rounded(r(6.))
                    }
                })
                .children(method.map(|m| badge(Some(&m), false, dark).mr(r(2.))))
                .child(div().flex_1().min_w_0().truncate().child(name))
                .child(
                    // The dot of an unsaved tab gives way to the close button.
                    div()
                        .relative()
                        .size(r(20.))
                        .flex_shrink_0()
                        .when(edited, |this| {
                            this.child(
                                div()
                                    .absolute()
                                    .top(r(6.))
                                    .left(r(6.))
                                    .size(r(8.))
                                    .rounded_full()
                                    .bg(draft)
                                    .group_hover("request-tab", |s| s.invisible()),
                            )
                        })
                        .child(
                            div()
                                .when(edited || !active, |this| {
                                    this.invisible().group_hover("request-tab", |s| s.visible())
                                })
                                .child(
                                    Button::new(("close-tab", index))
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::X)
                                        .text_color(icon)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.close_tab(close.clone(), window, cx)
                                        })),
                                ),
                        ),
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _, window, cx| {
                        this.close_tab(middle.clone(), window, cx)
                    }),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.show(open.clone(), cx)))
        });
        let tabs: Vec<_> = tabs.collect();
        div()
            .relative()
            .flex_shrink_0()
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .h(gpui::px(1.))
                    .bg(line),
            )
            .child(
                h_flex()
                    .id("tabs")
                    .h(r(40.))
                    .px(r(8.))
                    .gap(r(3.))
                    .items_end()
                    .overflow_x_scroll()
                    .children(tabs)
                    .child(
                        div().mb(r(4.)).flex_shrink_0().child(
                            bruno::icon_button("new-tab", IconName::Plus)
                                .tooltip("New request (Ctrl+N)")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if let Some(root) = this.root() {
                                        this.new_request(root, window, cx);
                                    }
                                })),
                        ),
                    ),
            )
    }

    /// No collection yet: the ways to get one.
    fn welcome(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let recent = self.session.read(cx).settings.recent.clone();
        let view = cx.entity();
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .child(
                div()
                    .text_size(r(22.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Brusso"),
            )
            .child(
                div()
                    .text_color(muted)
                    .child("Open a Bruno collection folder to begin."),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("open")
                            .primary()
                            .label("Open collection…")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.pick_folder(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("new-collection")
                            .outline()
                            .label("New collection…")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.new_collection(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("import").outline().label("Import…").on_click(
                            cx.listener(|this, _, window, cx| this.import_file(window, cx)),
                        ),
                    ),
            )
            .children(recent.into_iter().enumerate().map(|(i, folder)| {
                let view = view.clone();
                Button::new(("recent", i))
                    .ghost()
                    .small()
                    .label(folder.display().to_string())
                    .on_click(move |_, _, cx| {
                        view.update(cx, |this, cx| this.open_collection(folder.clone(), cx))
                    })
            }))
    }

    /// A collection with nothing open.
    fn idle(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .children(SHORTCUTS.map(|(what, keys)| {
                h_flex()
                    .w(r(320.))
                    .justify_between()
                    .child(div().text_color(muted).child(what))
                    .child(
                        div()
                            .px_1p5()
                            .rounded_sm()
                            .border_1()
                            .border_color(border)
                            .text_size(r(theme::TINY))
                            .child(keys),
                    )
            }))
            .child(
                div().pt_3().child(
                    Button::new("first-request")
                        .primary()
                        .small()
                        .label("New request")
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(root) = this.root() {
                                this.new_request(root, window, cx);
                            }
                        })),
                ),
            )
    }

    pub(super) fn main_area(&self, cx: &mut Context<Self>) -> impl IntoElement {
        if self.collection.is_none() {
            return v_flex().size_full().child(self.welcome(cx));
        }
        let content = match &self.active {
            Some(TabKey::File(path)) => self.panels.get(path).map(|p| p.clone().into_any_element()),
            Some(TabKey::Environments) => self
                .environments
                .as_ref()
                .map(|e| e.clone().into_any_element()),
            Some(TabKey::Runner) => self.runner.as_ref().map(|r| r.clone().into_any_element()),
            Some(TabKey::App(path)) => self.apps.get(path).map(|a| a.clone().into_any_element()),
            None => None,
        };
        v_flex()
            .size_full()
            .child(self.collection_bar(cx))
            .child(self.tab_bar(cx))
            .child(match content {
                Some(content) => div().flex_1().min_h_0().child(content),
                None => div().flex_1().min_h_0().child(self.idle(cx)),
            })
    }
}
