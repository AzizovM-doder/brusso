//! The collections column: header, search and the tree.

use std::ops::Range;
use std::path::PathBuf;

use gpui::{
    div, prelude::FluentBuilder as _, px, uniform_list, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Input,
    menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem},
    v_flex, ActiveTheme as _, Icon, Sizable as _,
};
use gpui_kit_assets::IconName;

use super::{BrussoApp, Command, TabKey};
use crate::collection::RowKind;
use crate::ui::theme;

const ROW: f32 = 28.;

/// The colored method label.
pub(super) fn badge(method: Option<&str>, broken: bool, dark: bool) -> gpui::Div {
    let label = match (method, broken) {
        (_, true) => "ERR".to_string(),
        (Some("DELETE"), _) => "DEL".to_string(),
        (Some("OPTIONS"), _) => "OPT".to_string(),
        (Some(m), _) => m.chars().take(5).collect(),
        (None, _) => "—".to_string(),
    };
    let color = if broken {
        theme::method_color("DELETE", dark)
    } else {
        theme::method_color(method.unwrap_or(""), dark)
    };
    div()
        .flex_shrink_0()
        .whitespace_nowrap()
        .text_size(px(10.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(color)
        .child(label)
}

fn menu_item(
    view: &Entity<BrussoApp>,
    path: &std::path::Path,
    label: &'static str,
    command: Command,
) -> PopupMenuItem {
    let (view, path) = (view.clone(), path.to_path_buf());
    PopupMenuItem::new(label).on_click(move |_, window, cx| {
        view.update(cx, |this, cx| {
            this.command(command, path.clone(), window, cx)
        })
    })
}

impl BrussoApp {
    /// The menu of a request or a folder, the collection being the top folder.
    fn tree_menu(
        view: Entity<Self>,
        path: PathBuf,
        folder: bool,
        root: bool,
        mut menu: PopupMenu,
    ) -> PopupMenu {
        let app = !folder && !root && brusso_run::apps::read(&path).is_ok_and(|a| a.standalone);
        let entries: &[(&str, Command)] = if app {
            &[
                ("Edit and open", Command::App),
                ("Rename", Command::Rename),
                ("Duplicate", Command::Duplicate),
                ("Delete", Command::Delete),
            ]
        } else if root {
            &[
                ("New request", Command::NewRequest),
                ("New folder", Command::NewFolder),
                ("Run collection", Command::Run),
                ("Collection settings", Command::Settings),
                ("Proxy and certificates…", Command::Network),
                ("Generate docs…", Command::Docs),
                ("Mock server…", Command::Mock),
                ("Secret manager…", Command::Secrets),
                ("New app", Command::NewApp),
                ("Git…", Command::Git),
            ]
        } else if folder {
            &[
                ("New request", Command::NewRequest),
                ("New folder", Command::NewFolder),
                ("Run folder", Command::Run),
                ("New app", Command::NewApp),
                ("Folder settings", Command::Settings),
                ("Rename", Command::Rename),
                ("Delete", Command::Delete),
            ]
        } else {
            &[
                ("Send", Command::Run),
                ("App…", Command::App),
                ("Rename", Command::Rename),
                ("Duplicate", Command::Duplicate),
                ("Delete", Command::Delete),
            ]
        };
        for &(label, command) in entries {
            menu = menu.item(menu_item(&view, &path, label, command));
        }
        menu
    }

    /// One line of the tree with its `⋯` button, shown while the mouse is on it.
    #[allow(clippy::too_many_arguments)]
    fn tree_line(
        &self,
        id: usize,
        depth: usize,
        lead: impl IntoElement,
        name: String,
        active: bool,
        edited: bool,
        path: PathBuf,
        folder: bool,
        root: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let hover = cx.theme().list_hover;
        let selected = cx.theme().list_active;
        let muted = cx.theme().muted_foreground;
        let view = cx.entity();
        h_flex()
            .id(("tree-line", id))
            .group("tree-line")
            .w_full()
            .h(px(ROW))
            .pl(px(8. + 14. * depth.min(12) as f32))
            .pr_1()
            .gap_2()
            .items_center()
            .cursor_pointer()
            .when(active, |this| this.bg(selected))
            .when(!active, |this| this.hover(move |s| s.bg(hover)))
            .child(lead)
            .child(div().flex_1().min_w_0().truncate().child(name))
            .when(edited, |this| {
                this.child(div().text_color(muted).child("•"))
            })
            .child(
                div()
                    .invisible()
                    .group_hover("tree-line", |s| s.visible())
                    // The row below must not take the click as well.
                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child({
                        let (view, path) = (view.clone(), path.clone());
                        Button::new(("tree-more", id))
                            .ghost()
                            .xsmall()
                            .icon(IconName::Ellipsis)
                            .dropdown_menu(move |menu, _, _| {
                                Self::tree_menu(view.clone(), path.clone(), folder, root, menu)
                            })
                    }),
            )
    }

    fn tree_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let dark = cx.theme().is_dark();
        let muted = cx.theme().muted_foreground;
        let view = cx.entity();
        let active_file = match &self.active {
            Some(TabKey::File(path)) => Some(path.clone()),
            _ => None,
        };
        range
            .filter_map(|index| {
                let row = self.rows.get(index)?.clone();
                let active = active_file.as_ref() == Some(&row.path);
                let panel = self.panels.get(&row.path).map(|p| p.read(cx));
                let edited = panel.is_some_and(|p| p.is_edited());
                let folder = matches!(row.kind, RowKind::Folder { .. });
                let lead = match &row.kind {
                    RowKind::Folder { open } => div().w(px(14.)).text_color(muted).child(
                        Icon::new(if *open {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .size_3p5(),
                    ),
                    RowKind::Request { method, broken } => {
                        // An edited method shows before it is saved.
                        let method = panel.and_then(|p| p.method()).or(method.clone());
                        badge(method.as_deref(), *broken, dark).w(px(38.))
                    }
                };
                let (view, path) = (view.clone(), row.path.clone());
                Some(
                    self.tree_line(
                        index,
                        row.depth + 1,
                        lead,
                        row.name.clone(),
                        active,
                        edited,
                        row.path.clone(),
                        folder,
                        false,
                        cx,
                    )
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.click_row(index, window, cx)),
                    )
                    .context_menu(move |menu, _, _| {
                        Self::tree_menu(view.clone(), path.clone(), folder, false, menu)
                    })
                    .into_any_element(),
                )
            })
            .collect()
    }

    pub(super) fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let muted = cx.theme().muted_foreground;

        let add = {
            let this = this.clone();
            let root = self.root();
            Button::new("add")
                .ghost()
                .xsmall()
                .icon(IconName::Plus)
                .tooltip("New")
                .dropdown_menu(move |mut menu, _, _| {
                    if let Some(root) = &root {
                        menu = menu
                            .item(menu_item(&this, root, "New request", Command::NewRequest))
                            .item(menu_item(&this, root, "New folder", Command::NewFolder))
                            .separator();
                    }
                    let (new, open) = (this.clone(), this.clone());
                    menu.item(PopupMenuItem::new("New collection…").on_click(
                        move |_, window, cx| {
                            new.update(cx, |this, cx| this.new_collection(window, cx))
                        },
                    ))
                    .item(
                        PopupMenuItem::new("Open collection…").on_click(move |_, window, cx| {
                            open.update(cx, |this, cx| this.pick_folder(window, cx))
                        }),
                    )
                })
        };
        let more = {
            let this = this.clone();
            let open_root = self.root().is_some();
            Button::new("sidebar-more")
                .ghost()
                .xsmall()
                .icon(IconName::EllipsisVertical)
                .tooltip("More")
                .dropdown_menu(move |mut menu, _, _| {
                    let (collapse, expand) = (this.clone(), this.clone());
                    let (import, export) = (this.clone(), this.clone());
                    let (search, history, cookies) = (this.clone(), this.clone(), this.clone());
                    menu = menu.item(PopupMenuItem::new("Import…").on_click(
                        move |_, window, cx| {
                            import.update(cx, |this, cx| this.import_file(window, cx))
                        },
                    ));
                    if open_root {
                        menu = menu.item(PopupMenuItem::new("Export collection…").on_click(
                            move |_, window, cx| {
                                export.update(cx, |this, cx| this.export_collection(window, cx))
                            },
                        ));
                    }
                    if open_root {
                        menu = menu.item(PopupMenuItem::new("Search requests (Ctrl+K)").on_click(
                            move |_, window, cx| {
                                search.update(cx, |this, cx| this.open_search(window, cx))
                            },
                        ));
                    }
                    menu = menu
                        .item(
                            PopupMenuItem::new("History…").on_click(move |_, window, cx| {
                                history.update(cx, |this, cx| this.open_history(window, cx))
                            }),
                        )
                        .item(
                            PopupMenuItem::new("Cookies…").on_click(move |_, window, cx| {
                                cookies.update(cx, |this, cx| this.open_cookies(window, cx))
                            }),
                        );
                    menu.separator()
                        .item(PopupMenuItem::new("Collapse all folders").on_click(
                            move |_, _, cx| collapse.update(cx, |this, cx| this.collapse_all(cx)),
                        ))
                        .item(
                            PopupMenuItem::new("Expand all folders").on_click(move |_, _, cx| {
                                expand.update(cx, |this, cx| {
                                    this.collapsed.clear();
                                    this.folded = false;
                                    this.refresh_rows(cx);
                                    cx.notify();
                                })
                            }),
                        )
                })
        };

        let header = h_flex()
            .h(px(32.))
            .flex_shrink_0()
            .pl_3()
            .pr_1()
            .gap_1()
            .items_center()
            .child(Icon::new(IconName::Box).size_3p5().text_color(muted))
            .child(
                div()
                    .flex_1()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Collections"),
            )
            .when(self.collection.is_some(), |header| {
                header.child(
                    Button::new("search-toggle")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Search)
                        .tooltip("Search (Ctrl+F)")
                        .on_click(
                            cx.listener(|this, _, window, cx| this.toggle_search(window, cx)),
                        ),
                )
            })
            .child(add)
            .child(more);

        let collection = self.collection.as_ref().map(|collection| {
            let root = collection.root.clone();
            let folded = self.folded;
            let lead = div().w(px(14.)).text_color(muted).child(
                Icon::new(if folded {
                    IconName::ChevronRight
                } else {
                    IconName::ChevronDown
                })
                .size_3p5(),
            );
            let (view, path) = (this.clone(), root.clone());
            self.tree_line(
                usize::MAX,
                0,
                lead,
                collection.name.clone(),
                false,
                false,
                root,
                true,
                true,
                cx,
            )
            .font_weight(gpui::FontWeight::MEDIUM)
            .on_click(cx.listener(|this, _, _, cx| {
                this.folded = !this.folded;
                cx.notify();
            }))
            .context_menu(move |menu, _, _| {
                Self::tree_menu(view.clone(), path.clone(), true, true, menu)
            })
        });

        let count = if self.folded { 0 } else { self.rows.len() };
        v_flex()
            .size_full()
            .bg(cx.theme().sidebar)
            .child(header)
            .when(self.search_open, |column| {
                column.child(
                    div()
                        .px_2()
                        .pb_1()
                        .child(Input::new(&self.search).small().cleanable(true)),
                )
            })
            .children(collection)
            .child(
                uniform_list("tree", count, move |range, _, cx| {
                    this.update(cx, |this, cx| this.tree_rows(range, cx))
                })
                .flex_1(),
            )
    }
}
