//! Right of the sidebar: the collection bar, the tabs and the open view.

use gpui::{
    div, prelude::FluentBuilder as _, px, Context, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex, ActiveTheme as _, Icon, Sizable as _,
};
use gpui_kit_assets::IconName;

use super::{sidebar::badge, BrussoApp, Command, TabKey};
use crate::ui::request::FileKind;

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
        Button::new("environment")
            .outline()
            .small()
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
                        PopupMenuItem::new(name.unwrap_or_else(|| "No Environment".into()))
                            .checked(checked)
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
                            PopupMenuItem::new(name.clone().unwrap_or_else(|| "None".into()))
                                .checked(checked)
                                .on_click(move |_, _, cx| {
                                    let name = name.clone();
                                    this.update(cx, |this, cx| this.select_global(name, cx))
                                }),
                        );
                    }
                }
                let this = view.clone();
                menu.separator()
                    .item(
                        PopupMenuItem::new("Configure…").on_click(move |_, window, cx| {
                            this.update(cx, |this, cx| this.open_environments(window, cx))
                        }),
                    )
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
            .h(px(38.))
            .flex_shrink_0()
            .px_3()
            .gap_1()
            .items_center()
            .child(Icon::new(IconName::Box).size_4().text_color(muted))
            .child(div().flex_1().min_w_0().truncate().pl_1().child(name))
            .child(
                Button::new("runner")
                    .ghost()
                    .small()
                    .icon(IconName::Play)
                    .tooltip("Run the collection")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_runner(None, window, cx)),
                    ),
            )
            .child(
                Button::new("environments")
                    .ghost()
                    .small()
                    .icon(IconName::Eye)
                    .tooltip("Environments (Ctrl+E)")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_environments(window, cx)),
                    ),
            )
            .child(
                Button::new("collection-settings")
                    .ghost()
                    .small()
                    .icon(IconName::Settings2)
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
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let accent = cx.theme().primary;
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
                .h_full()
                .flex_shrink_0()
                .max_w(px(220.))
                .pl_3()
                .pr_1()
                .gap_2()
                .items_center()
                .cursor_pointer()
                .border_b_2()
                .border_color(gpui::transparent_black())
                .when(active, |this| this.border_color(accent))
                .when(!active, |this| this.text_color(muted))
                .children(method.map(|m| badge(Some(&m), false, dark)))
                .child(div().min_w_0().truncate().child(name))
                .when(edited, |this| {
                    this.child(div().text_color(accent).child("•"))
                })
                .child(
                    Button::new(("close-tab", index))
                        .ghost()
                        .xsmall()
                        .icon(IconName::X)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_tab(close.clone(), window, cx)
                        })),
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
        h_flex()
            .id("tabs")
            .h(px(32.))
            .flex_shrink_0()
            .px_2()
            .overflow_x_scroll()
            .border_b_1()
            .border_color(border)
            .children(tabs)
            .child(
                div().pl_1().flex_shrink_0().child(
                    Button::new("new-tab")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Plus)
                        .tooltip("New request (Ctrl+N)")
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(root) = this.root() {
                                this.new_request(root, window, cx);
                            }
                        })),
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
                    .text_size(px(22.))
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
                    .w(px(320.))
                    .justify_between()
                    .child(div().text_color(muted).child(what))
                    .child(
                        div()
                            .px_1p5()
                            .rounded_sm()
                            .border_1()
                            .border_color(border)
                            .text_size(px(11.5))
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
