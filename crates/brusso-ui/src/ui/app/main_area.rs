//! Right of the sidebar: the collection bar, the tabs and the open view.

use gpui::{
    div, prelude::FluentBuilder as _, Context, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::DropdownMenu as _,
    v_flex, ActiveTheme as _, Sizable as _,
};
use gpui_kit_assets::IconName;

use super::{sidebar::badge, BrussoApp, Command, TabKey};
use crate::ui::{
    bruno,
    icons::icon,
    request::FileKind,
    theme::{self, r},
};

impl BrussoApp {
    /// The collection's name with what can be done with it.
    fn collection_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let colors = theme::colors(cx.theme().is_dark());
        let view = cx.entity();
        let name = self
            .collection
            .as_ref()
            .map(|c| c.name.clone())
            .unwrap_or_default();
        let open: Vec<_> = self
            .collections
            .iter()
            .map(|c| (c.name.clone(), c.root.clone()))
            .collect();
        let current = self.root();
        let switcher = {
            let view = view.clone();
            Button::new("collection-switcher")
                .ghost()
                .xsmall()
                .h(r(24.))
                .px(r(4.))
                .child(
                    h_flex()
                        .gap(r(4.))
                        .items_center()
                        .child(
                            div()
                                .max_w(r(160.))
                                .truncate()
                                .text_size(r(theme::TEXT))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .child(name),
                        )
                        .child(icon("chevron-down").size(r(14.)).text_color(muted)),
                )
                .dropdown_menu(move |mut menu, _, _| {
                    menu = menu.label("Collections");
                    for (name, path) in &open {
                        let this = view.clone();
                        let folder = path.clone();
                        menu = menu.item(
                            bruno::choice(name.clone(), current.as_ref() == Some(path)).on_click(
                                move |_, _, cx| {
                                    this.update(cx, |this, cx| {
                                        this.open_collection(folder.clone(), cx)
                                    })
                                },
                            ),
                        );
                    }
                    menu
                })
        };
        let overflow = {
            let view = view.clone();
            bruno::action("collection-more", "dots")
                .border_1()
                .border_color(theme::hex(colors.border))
                .rounded(gpui::px(6.))
                .dropdown_menu(move |menu, _, _| {
                    let entry = |label: &str, command: Command| {
                        let this = view.clone();
                        bruno::item(label.to_string()).on_click(move |_, window, cx| {
                            this.update(cx, |this, cx| {
                                if let Some(root) = this.root() {
                                    this.command(command, root, window, cx);
                                }
                            })
                        })
                    };
                    let history = view.clone();
                    menu.item(bruno::item("History").on_click(move |_, window, cx| {
                        history.update(cx, |this, cx| this.open_history(window, cx))
                    }))
                    .item(entry("Mock server…", Command::Mock))
                    .item(entry("Proxy and certificates…", Command::Network))
                    .item(entry("Secret manager…", Command::Secrets))
                    .separator()
                    .item(entry("Collection settings", Command::Settings))
                })
        };
        h_flex()
            .h(r(43.5))
            .pt(r(2.))
            .flex_shrink_0()
            .pl(r(16.))
            .pr(r(16.))
            .gap(r(8.))
            .items_center()
            .child(
                div()
                    .p(r(4.))
                    .child(icon("box").size(r(18.)).text_color(muted)),
            )
            .child(div().flex_1().min_w_0().flex().child(switcher))
            .children(self.git_button(cx))
            .child(
                bruno::action("runner", "run")
                    .tooltip("Run the collection")
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_runner(None, window, cx)),
                    ),
            )
            .child(overflow)
            .child(self.environment_selector(cx))
    }

    /// Bruno's "Initialize Git", or the branch once there is a repository.
    fn git_button(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let root = self.root()?;
        let colors = theme::colors(cx.theme().is_dark());
        let head = brusso_run::git::head_of(&root);
        let label = head.clone().unwrap_or_else(|| "Initialize Git".to_string());
        Some(
            bruno::button("git-header")
                .ghost()
                .h(r(24.))
                .px(r(6.))
                .border_1()
                .border_color(theme::hex(colors.border))
                .rounded(gpui::px(6.))
                .child(
                    h_flex()
                        .gap(r(4.))
                        .items_center()
                        .text_size(r(theme::TEXT))
                        .child(
                            icon("git-branch")
                                .size(r(14.))
                                .text_color(theme::hex(colors.accent_text)),
                        )
                        .child(div().max_w(r(160.)).truncate().child(label)),
                )
                .tooltip(if head.is_some() {
                    "Git"
                } else {
                    "Initialize Git repository for this collection"
                })
                .on_click(
                    cx.listener(move |this, _, window, cx| this.open_git(root.clone(), window, cx)),
                ),
        )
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
                            .then(|| panel.tab_method())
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
                TabKey::Preferences => (None, "Preferences".to_string(), false),
                TabKey::Git(_) => (None, "Git UI".to_string(), false),
                TabKey::App(path) => match self.apps.get(path) {
                    Some(app) => {
                        let app = app.read(cx);
                        (Some("APP".to_string()), app.name(), app.is_edited(cx))
                    }
                    None => (None, String::new(), false),
                },
            };
            let (open, close, middle) = (tab.clone(), tab.clone(), tab.clone());
            let preview = !edited && self.preview.as_ref() == Some(tab);
            h_flex()
                .id(("tab", index))
                .group("request-tab")
                .flex_shrink_0()
                .min_w(r(80.))
                .max_w(r(180.))
                .px(r(8.))
                .gap(r(4.))
                .relative()
                .when(preview, |this| this.italic())
                .items_center()
                .cursor_pointer()
                .border_1()
                .map(|this| {
                    if active {
                        // Open tabs join the page below, over the line.
                        this.h(r(38.))
                            .pb(r(6.))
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
                .when(matches!(tab, TabKey::Git(_)), |this| {
                    this.child(
                        crate::ui::icons::icon("git")
                            .size(r(14.))
                            .text_color(theme::hex(colors.accent_text)),
                    )
                })
                .child(div().flex_1().min_w_0().truncate().child(name))
                // As Bruno's, the dot of an unsaved tab and the close button
                // sit over the end of the name and take no room of their own.
                .when(edited, |this| {
                    this.child(
                        div()
                            .absolute()
                            .right(r(3.))
                            .top(r(11.))
                            .size(r(8.))
                            .rounded_full()
                            .bg(draft)
                            .group_hover("request-tab", |s| s.invisible()),
                    )
                })
                .child(
                    div()
                        .absolute()
                        .right(r(1.))
                        .top(r(5.))
                        .invisible()
                        .group_hover("request-tab", |s| s.visible())
                        .child(
                            Button::new(("close-tab", index))
                                .ghost()
                                .xsmall()
                                .bg(background)
                                .icon(IconName::X)
                                .text_color(icon)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.close_tab(close.clone(), window, cx)
                                })),
                        ),
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _, window, cx| {
                        this.close_tab(middle.clone(), window, cx)
                    }),
                )
                .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                    // A second click keeps a preview tab.
                    if event.click_count() > 1 {
                        this.preview = None;
                    }
                    this.show(open.clone(), cx)
                }))
        });
        let tabs: Vec<_> = tabs.collect();
        div()
            .relative()
            .flex_shrink_0()
            .child(
                div()
                    .absolute()
                    .bottom(r(2.))
                    .left_0()
                    .right_0()
                    .h(gpui::px(1.))
                    .bg(line),
            )
            .child(
                h_flex()
                    .id("tabs")
                    .h(r(39.5))
                    .px(r(11.))
                    .gap(r(3.))
                    .items_end()
                    .overflow_x_scroll()
                    .children(tabs)
                    .child(
                        div().mb(r(4.)).ml(r(13.)).flex_shrink_0().child(
                            bruno::icon_button("new-tab", IconName::Plus)
                                .tooltip(crate::ui::keys("New request (Ctrl+N)"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if let Some(root) = this.root() {
                                        this.new_request(root, window, cx);
                                    }
                                })),
                        ),
                    ),
            )
    }

    pub(super) fn main_area(&self, cx: &mut Context<Self>) -> impl IntoElement {
        // With no tab at all Bruno shows only its start page.
        if self.tabs.is_empty() {
            return v_flex().size_full().child(self.start_page(cx));
        }
        let content = match &self.active {
            Some(TabKey::File(path)) => self.panels.get(path).map(|p| p.clone().into_any_element()),
            Some(TabKey::Environments) => self
                .environments
                .as_ref()
                .map(|e| e.clone().into_any_element()),
            Some(TabKey::Runner) => self.runner.as_ref().map(|r| r.clone().into_any_element()),
            Some(TabKey::Git(root)) => self.gits.get(root).map(|g| g.clone().into_any_element()),
            Some(TabKey::Preferences) => self
                .preferences
                .as_ref()
                .map(|p| p.clone().into_any_element()),
            Some(TabKey::App(path)) => self.apps.get(path).map(|a| a.clone().into_any_element()),
            None => None,
        };
        v_flex()
            .size_full()
            .when(self.collection.is_some(), |this| {
                this.child(self.collection_bar(cx))
            })
            .child(self.tab_bar(cx))
            .child(match content {
                Some(content) => div().flex_1().min_h_0().child(content),
                None => div().flex_1().min_h_0().child(self.start_page(cx)),
            })
    }
}
