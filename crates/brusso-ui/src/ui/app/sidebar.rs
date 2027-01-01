//! The collections column: header, search and the tree.

use crate::ui::bruno;
use std::ops::Range;
use std::path::PathBuf;

use gpui::{
    div, prelude::FluentBuilder as _, uniform_list, AppContext as _, Context, DragMoveEvent,
    Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Window,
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
use crate::collection::{Row, RowKind};
use crate::ui::theme::{self, r};

/// A line of Bruno's tree is 1.6 rem high.
const ROW: f32 = 25.6;
/// The step to the right for each folder, with its guide line.
const INDENT: f32 = 16.;

/// A line of the tree being dragged.
#[derive(Clone)]
pub(super) struct Dragged {
    pub path: PathBuf,
    pub name: String,
    pub folder: bool,
}

/// What follows the mouse during a drag.
impl Render for Dragged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(r(8.))
            .py(r(2.))
            .rounded(r(6.))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .text_color(cx.theme().popover_foreground)
            .text_size(r(theme::SMALL))
            .child(self.name.clone())
    }
}

/// Where on a line the dragged one would land.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Zone {
    Before,
    Into,
    After,
}

/// `at` is how far down the line the mouse is, from 0 to 1.
fn zone(at: f32, dragged_folder: bool, folder: bool, root: bool) -> Zone {
    match (root, folder, dragged_folder) {
        (true, ..) | (false, true, false) => Zone::Into,
        (false, true, true) if at < 0.25 => Zone::Before,
        (false, true, true) if at > 0.75 => Zone::After,
        (false, true, true) => Zone::Into,
        (false, false, true) => Zone::Before,
        (false, false, false) if at < 0.5 => Zone::Before,
        (false, false, false) => Zone::After,
    }
}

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
        .text_size(r(theme::TINY))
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
    bruno::item(label).on_click(move |_, window, cx| {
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
                ("Close collection", Command::Close),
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
        let colors = theme::colors(cx.theme().is_dark());
        let hover = cx.theme().list_hover;
        let selected = cx.theme().list_active;
        let selected_hover = theme::hex(colors.accent_text).opacity(0.16);
        let bar = theme::hex(colors.accent);
        let guide = theme::hex(colors.indent);
        let muted = cx.theme().muted_foreground;
        let view = cx.entity();
        h_flex()
            .id(("tree-line", id))
            .group("tree-line")
            .w_full()
            .h(r(ROW))
            .pr(r(8.))
            .items_center()
            .cursor_pointer()
            .border_l(gpui::px(3.))
            .border_color(gpui::transparent_black())
            .when(active, |this| {
                this.bg(selected)
                    .border_color(bar)
                    .hover(move |s| s.bg(selected_hover))
            })
            .when(!active, |this| this.hover(move |s| s.bg(hover)))
            .children((0..depth.min(12)).map(|_| {
                div()
                    .w(r(INDENT))
                    .h_full()
                    .flex_shrink_0()
                    .border_r_1()
                    .border_color(guide)
            }))
            .child(div().pl(r(if depth == 0 { 4. } else { 8. })).child(lead))
            .child(div().flex_1().min_w_0().truncate().pl(r(4.)).child(name))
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

    /// Lets a line be picked up, and others be let go on it.
    fn draggable(
        &self,
        line: gpui::Stateful<gpui::Div>,
        row: &Row,
        folder: bool,
        root: bool,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let accent = theme::hex(theme::colors(cx.theme().is_dark()).accent);
        let shown = self
            .drop_at
            .as_ref()
            .filter(|(path, _)| *path == row.path && cx.has_active_drag())
            .map(|(_, zone)| *zone);
        let (path, drop_path) = (row.path.clone(), row.path.clone());
        line.map(|line| match shown {
            Some(Zone::Before) => line.border_t_2().border_color(accent),
            Some(Zone::After) => line.border_b_2().border_color(accent),
            Some(Zone::Into) => line.bg(accent.opacity(0.18)),
            None => line,
        })
        .when(!root, |line| {
            let dragged = Dragged {
                path: row.path.clone(),
                name: row.name.clone(),
                folder,
            };
            line.on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
        })
        .on_drag_move(
            cx.listener(move |this, event: &DragMoveEvent<Dragged>, _, cx| {
                let (bounds, at) = (event.bounds, event.event.position);
                if !bounds.contains(&at) {
                    return;
                }
                let dragged = event.drag(cx);
                let down = f32::from(at.y - bounds.origin.y) / f32::from(bounds.size.height);
                let found = (dragged.path != path)
                    .then(|| (path.clone(), zone(down, dragged.folder, folder, root)));
                if this.drop_at != found {
                    this.drop_at = found;
                    cx.notify();
                }
            }),
        )
        .on_drop(cx.listener(move |this, dragged: &Dragged, window, cx| {
            if let Some((path, zone)) = this.drop_at.take() {
                if path == drop_path {
                    this.move_dragged(dragged, &path, zone, window, cx);
                }
            }
            cx.notify();
        }))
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
                let root = matches!(row.kind, RowKind::Collection { .. });
                let folder = root || matches!(row.kind, RowKind::Folder { .. });
                let lead = match &row.kind {
                    RowKind::Collection { open } | RowKind::Folder { open } => {
                        div().w(r(16.)).text_color(muted).child(
                            Icon::new(if *open {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .size_4(),
                        )
                    }
                    RowKind::Request { method, broken } => {
                        // An edited method shows before it is saved.
                        let method = panel.and_then(|p| p.method()).or(method.clone());
                        badge(method.as_deref(), *broken, dark)
                            .min_w(r(34.))
                            .mr(r(4.))
                    }
                };
                let (view, path) = (view.clone(), row.path.clone());
                Some(
                    self.tree_line(
                        index,
                        row.depth,
                        lead,
                        row.name.clone(),
                        active,
                        edited,
                        row.path.clone(),
                        folder,
                        root,
                        cx,
                    )
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.click_row(index, window, cx)),
                    )
                    .map(|line| self.draggable(line, &row, folder, root, cx))
                    .context_menu(move |menu, _, _| {
                        Self::tree_menu(view.clone(), path.clone(), folder, root, menu)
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
                    let (new, open, bruno) = (this.clone(), this.clone(), this.clone());
                    let cloned = this.clone();
                    menu.item(
                        bruno::item("New collection…").on_click(move |_, window, cx| {
                            new.update(cx, |this, cx| this.new_collection(window, cx))
                        }),
                    )
                    .item(
                        bruno::item("Open collection…").on_click(move |_, window, cx| {
                            open.update(cx, |this, cx| this.pick_folder(window, cx))
                        }),
                    )
                    .item(
                        bruno::item("Clone repository…").on_click(move |_, window, cx| {
                            cloned.update(cx, |this, cx| this.clone_repository(window, cx))
                        }),
                    )
                    .item(
                        bruno::item("Open what Bruno has").on_click(move |_, _, cx| {
                            bruno.update(cx, |this, cx| this.import_bruno(cx))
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
                    menu = menu.item(bruno::item("Import…").on_click(move |_, window, cx| {
                        import.update(cx, |this, cx| this.import_file(window, cx))
                    }));
                    if open_root {
                        menu = menu.item(bruno::item("Export collection…").on_click(
                            move |_, window, cx| {
                                export.update(cx, |this, cx| this.export_collection(window, cx))
                            },
                        ));
                    }
                    if open_root {
                        menu = menu.item(bruno::item("Search requests (Ctrl+K)").on_click(
                            move |_, window, cx| {
                                search.update(cx, |this, cx| this.open_search(window, cx))
                            },
                        ));
                    }
                    menu = menu
                        .item(bruno::item("History…").on_click(move |_, window, cx| {
                            history.update(cx, |this, cx| this.open_history(window, cx))
                        }))
                        .item(bruno::item("Cookies…").on_click(move |_, window, cx| {
                            cookies.update(cx, |this, cx| this.open_cookies(window, cx))
                        }));
                    menu.separator()
                        .item(
                            bruno::item("Collapse all folders").on_click(move |_, _, cx| {
                                collapse.update(cx, |this, cx| this.collapse_all(cx))
                            }),
                        )
                        .item(bruno::item("Expand all folders").on_click(move |_, _, cx| {
                            expand.update(cx, |this, cx| this.expand_all(cx))
                        }))
                })
        };

        let header = h_flex()
            .h(r(28.))
            .flex_shrink_0()
            .pl(r(8.))
            .pr(r(4.))
            .gap(r(1.))
            .items_center()
            .child(
                div()
                    .w(r(24.))
                    .pr(r(6.))
                    .child(Icon::new(IconName::Box).size_4().text_color(muted)),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(r(theme::SMALL))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Collections"),
            )
            .when(!self.collections.is_empty(), |header| {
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

        let count = self.rows.len();
        v_flex()
            .size_full()
            .pt(r(4.))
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
            .child(
                uniform_list("tree", count, move |range, _, cx| {
                    this.update(cx, |this, cx| this.tree_rows(range, cx))
                })
                .flex_1()
                .min_h_0(),
            )
    }
}
