//! What Bruno shows while no tab is open: its name, three things worth knowing,
//! the ways to get going and the buttons that make something new.

use gpui::{
    div, prelude::FluentBuilder as _, Context, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::{h_flex, v_flex, ActiveTheme as _};

use super::BrussoApp;
use crate::ui::{
    bruno,
    icons::icon,
    theme::{self, r},
};

const POINTS: [(&str, &str, &str); 3] = [
    (
        "files",
        "Collections stored as files",
        "Each collection is a folder on your computer, and each request a plain .bru file.",
    ),
    (
        "git-branch",
        "Works with Git",
        "Branch, commit and review collections like code, with the provider you use.",
    ),
    (
        "lock",
        "Private",
        "No account and no cloud. Your work stays on this computer.",
    ),
];

const HELP: [(&str, &str, &str); 2] = [
    (
        "book",
        "Documentation",
        "https://github.com/AzizovM-doder/brusso#readme",
    ),
    (
        "github",
        "Suggest a feature or report an issue",
        "https://github.com/AzizovM-doder/brusso/issues",
    ),
];

impl BrussoApp {
    pub(super) fn start_page(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme::colors(cx.theme().is_dark());
        let text = theme::hex(colors.foreground);
        let muted = theme::hex(colors.muted);
        let accent = theme::hex(colors.accent_text);
        let line = theme::hex(colors.border);

        let link = move |id: SharedString, name: &'static str, label: SharedString| {
            h_flex()
                .id(id)
                .py(r(5.))
                .gap(r(8.))
                .items_center()
                .cursor_pointer()
                .text_color(accent)
                .hover(|this| this.underline())
                .child(icon(name).size(r(16.)))
                .child(div().min_w_0().truncate().child(label))
        };
        let heading = move |title: &'static str| {
            div()
                .mb(r(10.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(text)
                .child(title)
        };

        let recent: Vec<_> = self
            .session
            .read(cx)
            .settings
            .recent
            .iter()
            .filter(|path| !self.collections.iter().any(|c| &c.root == *path))
            .take(4)
            .cloned()
            .collect();
        let view = cx.entity();
        let start = v_flex()
            .child(heading("Start"))
            .child(
                link("start-open".into(), "folder-open", "Open collection".into())
                    .on_click(cx.listener(|this, _, window, cx| this.pick_folder(window, cx))),
            )
            .child(
                link("start-import".into(), "download", "Import".into())
                    .on_click(cx.listener(|this, _, window, cx| this.import_file(window, cx))),
            )
            .child(
                link(
                    "start-clone".into(),
                    "git-branch",
                    "Clone a collection from Git".into(),
                )
                .on_click(cx.listener(|this, _, window, cx| this.clone_repository(window, cx))),
            )
            .child(
                link("start-bruno".into(), "box", "Open what Bruno has".into())
                    .on_click(cx.listener(|this, _, _, cx| this.import_bruno(cx))),
            )
            .children(recent.into_iter().enumerate().map(|(i, folder)| {
                let view = view.clone();
                let label = folder
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| folder.display().to_string());
                link(format!("start-recent-{i}").into(), "history", label.into()).on_click(
                    move |_, _, cx| {
                        view.update(cx, |this, cx| this.open_collection(folder.clone(), cx))
                    },
                )
            }));

        let help = v_flex()
            .child(heading("Help"))
            .children(HELP.map(|(name, label, url)| {
                link(label.into(), name, label.into()).on_click(move |_, _, cx| cx.open_url(url))
            }));

        let root = self.root();
        let open = root.is_some();
        let create = h_flex()
            .justify_center()
            .gap(r(4.))
            .items_center()
            .when(open, |row| {
                let requests = [
                    ("new-http", "api", "New HTTP request", 0usize),
                    ("new-graphql", "brand-graphql", "New GraphQL request", 1),
                    ("new-grpc", "code", "New gRPC request", 3),
                    ("new-ws", "plug-connected", "New WebSocket request", 2),
                ];
                row.children(requests.map(|(id, name, label, kind)| {
                    bruno::action(id, name)
                        .w(r(32.))
                        .h(r(32.))
                        .tooltip(label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(root) = this.root() {
                                this.new_request_as(root, kind, window, cx);
                            }
                        }))
                }))
                .child(div().w(gpui::px(1.)).h(r(18.)).mx(r(6.)).bg(line))
            })
            .child(
                bruno::action("start-new-collection", "box")
                    .w(r(32.))
                    .h(r(32.))
                    .tooltip("New collection")
                    .on_click(cx.listener(|this, _, window, cx| this.new_collection(window, cx))),
            )
            .when(open, |row| {
                row.child(
                    bruno::action("start-new-global", "world")
                        .w(r(32.))
                        .h(r(32.))
                        .tooltip("New global environment")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_global_environments(window, cx)
                        })),
                )
                .child(
                    bruno::action("start-new-mock", "server-2")
                        .w(r(32.))
                        .h(r(32.))
                        .tooltip("New mock server")
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(root) = this.root() {
                                this.command(super::Command::Mock, root, window, cx);
                            }
                        })),
                )
            });

        let points = h_flex()
            .w_full()
            .flex_wrap()
            .gap(r(12.))
            .mb(r(42.))
            .children(POINTS.map(|(name, title, body)| {
                v_flex()
                    .flex_1()
                    .min_w(r(200.))
                    .px(r(16.))
                    .py(r(14.))
                    .rounded(r(8.))
                    .border_1()
                    .border_color(line)
                    .child(
                        h_flex()
                            .gap(r(8.))
                            .mb(r(6.))
                            .items_center()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(icon(name).size(r(16.)))
                            .child(title),
                    )
                    .child(div().text_color(muted).child(body))
            }));

        div()
            .id("start-page")
            .size_full()
            .overflow_y_scroll()
            .text_color(text)
            .text_size(r(theme::TEXT))
            .child(
                v_flex()
                    .mx_auto()
                    .w_full()
                    .max_w(r(730.))
                    .px(r(24.))
                    .py(r(48.))
                    .items_center()
                    .child(
                        v_flex()
                            .items_center()
                            .mb(r(36.))
                            .child(gpui::img("icons/logo.svg").size(r(64.)))
                            .child(
                                div()
                                    .mt(r(8.))
                                    .text_size(r(28.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Brusso"),
                            )
                            .child(
                                div()
                                    .mt(r(4.))
                                    .text_color(muted)
                                    .child("A fast, local API client for Bruno collections."),
                            ),
                    )
                    .child(points)
                    .child(
                        h_flex()
                            .flex_wrap()
                            .justify_center()
                            .items_start()
                            .gap(r(80.))
                            .child(start)
                            .child(help),
                    )
                    .child(
                        div()
                            .mt(r(42.))
                            .mb(r(10.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Or create new"),
                    )
                    .child(create),
            )
    }
}
