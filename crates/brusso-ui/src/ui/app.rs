//! The window: top bar, sidebar, the open request and the bottom bar.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;

use brusso_http::Client;
use gpui::{
    div, prelude::FluentBuilder as _, px, uniform_list, AnyWindowHandle, App, AppContext as _,
    Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions,
    Render, StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    h_flex, h_resizable,
    menu::{DropdownMenu as _, PopupMenuItem},
    resizable_panel, v_flex, ActiveTheme as _, Disableable as _, IconName, Sizable as _,
    WindowExt as _,
};

use super::{
    request::{Reload, RequestPanel, Session},
    theme, SaveRequest, SendRequest,
};
use crate::collection::{self, Collection, Row, RowKind};

pub struct BrussoApp {
    session: Entity<Session>,
    collection: Option<Collection>,
    /// Folders opened before, newest first.
    recent: Vec<PathBuf>,
    environment: Option<usize>,
    collapsed: HashSet<PathBuf>,
    rows: Vec<Row>,
    /// Kept while the app runs, so edits and responses survive switching.
    panels: HashMap<PathBuf, Entity<RequestPanel>>,
    active: Option<PathBuf>,
    dark: bool,
    message: Option<String>,
}

/// Runs `run` on the open request. Registered globally, so the shortcuts work
/// wherever the focus is, or with no focus at all.
fn on_active<A: gpui::Action>(
    view: &Entity<BrussoApp>,
    window: AnyWindowHandle,
    cx: &mut App,
    run: fn(&mut RequestPanel, &mut Window, &mut Context<RequestPanel>),
) {
    let view = view.downgrade();
    cx.on_action(move |_: &A, cx| {
        let view = view.clone();
        // The window is busy dispatching the keystroke right now.
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                let panel = view.upgrade().and_then(|view| view.read(cx).active_panel());
                if let Some(panel) = panel {
                    panel.update(cx, |panel, cx| run(panel, window, cx));
                }
            });
        });
    });
}

pub fn bind_actions(view: &Entity<BrussoApp>, window: AnyWindowHandle, cx: &mut App) {
    on_active::<SendRequest>(view, window, cx, RequestPanel::send);
    on_active::<SaveRequest>(view, window, cx, |panel, _, cx| panel.save(false, cx));
}

/// Closing the window with edits that are not on disk asks first.
pub fn guard_close(view: &Entity<BrussoApp>, window: &mut Window, cx: &mut App) {
    let view = view.downgrade();
    window.on_window_should_close(cx, move |window, cx| {
        let Some(view) = view.upgrade() else {
            return true;
        };
        let unsaved = view.read(cx).unsaved(cx);
        if unsaved.is_empty() {
            return true;
        }
        // Closing again while the question is open must not stack another.
        if !window.has_active_dialog(cx) {
            ask_before_closing(view, &unsaved, window, cx);
        }
        false
    });
}

fn ask_before_closing(
    view: Entity<BrussoApp>,
    unsaved: &[Entity<RequestPanel>],
    window: &mut Window,
    cx: &mut App,
) {
    const SHOWN: usize = 5;
    let mut names: Vec<String> = unsaved.iter().map(|p| p.read(cx).name()).collect();
    if names.len() > SHOWN {
        let more = names.len() - SHOWN;
        names.truncate(SHOWN);
        names.push(format!("and {more} more"));
    }
    let names = names.join(", ");

    window.open_dialog(cx, move |dialog, _, _| {
        let view = view.clone();
        dialog
            .title("Unsaved changes")
            .child(format!("Not saved: {names}"))
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("keep-open")
                            .outline()
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("discard")
                            .outline()
                            .label("Close without saving")
                            .on_click(|_, window, _| window.remove_window()),
                    )
                    .child(
                        Button::new("save-all")
                            .primary()
                            .label("Save and close")
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                if view.update(cx, |view, cx| view.save_all(cx)) {
                                    window.remove_window();
                                }
                            }),
                    ),
            )
    });
}

impl BrussoApp {
    /// Requests with edits, from every collection opened so far.
    fn unsaved(&self, cx: &App) -> Vec<Entity<RequestPanel>> {
        let mut unsaved: Vec<_> = self
            .panels
            .iter()
            .filter(|(_, panel)| panel.read(cx).is_edited())
            .collect();
        unsaved.sort_by_key(|(path, _)| *path);
        unsaved
            .into_iter()
            .map(|(_, panel)| panel.clone())
            .collect()
    }

    /// Saves every edited request. If one cannot be saved it is opened, so its
    /// error can be read, and `false` is returned.
    fn save_all(&mut self, cx: &mut Context<Self>) -> bool {
        for panel in self.unsaved(cx) {
            panel.update(cx, |panel, cx| panel.save(false, cx));
        }
        let Some(failed) = self.unsaved(cx).first().cloned() else {
            return true;
        };
        self.active = Some(failed.read(cx).path().to_path_buf());
        self.message = Some("Not closed: a request could not be saved.".to_string());
        cx.notify();
        false
    }

    pub fn new(folder: Option<PathBuf>, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let (client, message) = match Client::new() {
            Ok(client) => (Some(client), None),
            Err(error) => (None, Some(error.to_string())),
        };
        let session = cx.new(|_| Session {
            client,
            environment: None,
        });
        let mut this = BrussoApp {
            session,
            collection: None,
            recent: Vec::new(),
            environment: None,
            collapsed: HashSet::new(),
            rows: Vec::new(),
            panels: HashMap::new(),
            active: None,
            dark: false,
            message,
        };
        if let Some(folder) = folder {
            this.open_collection(folder, cx);
        }
        this
    }

    fn open_collection(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        match Collection::open(&folder) {
            Err(error) => {
                self.message = Some(format!("Cannot open {}: {error}", folder.display()));
            }
            Ok(collection) => {
                self.recent.retain(|p| *p != collection.root);
                self.recent.insert(0, collection.root.clone());
                self.recent.truncate(8);
                self.collection = Some(collection);
                // Unedited requests are read again, so changes made to the
                // files by another program show up.
                self.panels.retain(|_, panel| panel.read(cx).is_edited());
                self.collapsed.clear();
                self.active = None;
                self.message = None;
                self.select_environment(None, cx);
                self.refresh_rows();
            }
        }
        cx.notify();
    }

    fn pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = paths.await;
            let _ = this.update(cx, |this, cx| match picked {
                Ok(Ok(Some(mut paths))) if !paths.is_empty() => {
                    this.open_collection(paths.remove(0), cx)
                }
                Ok(Ok(_)) => {}
                _ => {
                    this.message = Some(
                        "The folder picker is not available; start with `brusso <folder>`."
                            .to_string(),
                    );
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn select_environment(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        self.environment = index;
        let environment = index
            .and_then(|i| self.collection.as_ref()?.environments.get(i))
            .map(|e| e.environment.clone());
        self.session.update(cx, |session, _| {
            session.environment = environment;
        });
        cx.notify();
    }

    fn refresh_rows(&mut self) {
        self.rows = self
            .collection
            .as_ref()
            .map(|c| c.rows(&self.collapsed))
            .unwrap_or_default();
    }

    fn click_row(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(index).cloned() else {
            return;
        };
        match row.kind {
            RowKind::Folder { open } => {
                if open {
                    self.collapsed.insert(row.path);
                } else {
                    self.collapsed.remove(&row.path);
                }
                self.refresh_rows();
            }
            RowKind::Request { .. } => {
                if !self.panels.contains_key(&row.path) {
                    if let Err(error) = self.load_panel(row.path.clone(), window, cx) {
                        self.message = Some(format!("{}: {error}", row.name));
                        cx.notify();
                        return;
                    }
                }
                self.message = None;
                self.active = Some(row.path);
            }
        }
        cx.notify();
    }

    fn load_panel(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let (source, doc) = collection::read_source(&path)?;
        let session = self.session.clone();
        let file = path.clone();
        let root = self.collection.as_ref().map(|c| c.root.clone());
        let panel = cx.new(|cx| RequestPanel::new(session, file, root, source, doc, window, cx));
        // The sidebar shows the method and edit marker.
        cx.observe(&panel, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&panel, window, |this, panel, _: &Reload, window, cx| {
            let path = panel.read(cx).path().to_path_buf();
            if let Err(error) = this.load_panel(path, window, cx) {
                // The edits stay: there is nothing to replace them with.
                this.message = Some(format!("Cannot reload: {error}"));
            }
            cx.notify();
        })
        .detach();
        self.panels.insert(path, panel);
        Ok(())
    }

    fn active_panel(&self) -> Option<Entity<RequestPanel>> {
        self.panels.get(self.active.as_ref()?).cloned()
    }

    fn set_dark(&mut self, dark: bool, cx: &mut Context<Self>) {
        self.dark = dark;
        theme::apply(dark, cx);
        cx.notify();
    }

    fn top_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let name = self
            .collection
            .as_ref()
            .map_or("No collection".to_string(), |c| c.name.clone());
        let recent = self.recent.clone();
        let current = self.collection.as_ref().map(|c| c.root.clone());
        let collection_menu = Button::new("collection")
            .ghost()
            .dropdown_caret(true)
            .icon(IconName::FolderOpen)
            .label(name)
            .dropdown_menu(move |mut menu, _, _| {
                for path in &recent {
                    let this = this.clone();
                    let folder = path.clone();
                    menu = menu.item(
                        PopupMenuItem::new(path.display().to_string())
                            .checked(current.as_ref() == Some(path))
                            .on_click(move |_, _, cx| {
                                this.update(cx, |this, cx| this.open_collection(folder.clone(), cx))
                            }),
                    );
                }
                let this = this.clone();
                menu.item(
                    PopupMenuItem::new("Open folder…").on_click(move |_, window, cx| {
                        this.update(cx, |this, cx| this.pick_folder(window, cx))
                    }),
                )
            });

        let this = cx.entity();
        let selected = self.environment;
        let environments: Vec<String> = self
            .collection
            .iter()
            .flat_map(|c| c.environments.iter().map(|e| e.name.clone()))
            .collect();
        let label = selected
            .and_then(|i| environments.get(i).cloned())
            .unwrap_or_else(|| "No Environment".to_string());
        let environment_menu = Button::new("environment")
            .outline()
            .small()
            .dropdown_caret(true)
            .label(label)
            .dropdown_menu(move |mut menu, _, _| {
                let choices = std::iter::once((None, "No Environment".to_string())).chain(
                    environments
                        .iter()
                        .enumerate()
                        .map(|(i, name)| (Some(i), name.clone())),
                );
                for (index, name) in choices {
                    let this = this.clone();
                    menu = menu.item(
                        PopupMenuItem::new(name)
                            .checked(selected == index)
                            .on_click(move |_, _, cx| {
                                this.update(cx, |this, cx| this.select_environment(index, cx))
                            }),
                    );
                }
                menu
            });

        h_flex()
            .h(px(44.))
            .flex_shrink_0()
            .px_2()
            .justify_between()
            .items_center()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(collection_menu)
            .child(
                h_flex().gap_2().child(environment_menu).child(
                    Button::new("runner")
                        .outline()
                        .small()
                        .icon(IconName::Play)
                        .label("Runner")
                        .disabled(true),
                ),
            )
    }

    fn tree_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let dark = cx.theme().is_dark();
        let hover = cx.theme().list_hover;
        let selected = cx.theme().list_active;
        let muted = cx.theme().muted_foreground;
        range
            .filter_map(|index| {
                let row = self.rows.get(index)?;
                let active = self.active.as_ref() == Some(&row.path);
                let panel = self.panels.get(&row.path).map(|p| p.read(cx));
                let edited = panel.is_some_and(|p| p.is_edited());

                let lead = match &row.kind {
                    RowKind::Folder { open } => div().w(px(14.)).child(if *open {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    }),
                    RowKind::Request { method, broken } => {
                        // An edited method shows before it is saved.
                        let method = panel.and_then(|p| p.method()).or(method.clone());
                        let label = match (&method, broken) {
                            (_, true) => "ERR".to_string(),
                            (Some(m), _) if m == "DELETE" => "DEL".to_string(),
                            (Some(m), _) if m == "OPTIONS" => "OPT".to_string(),
                            (Some(m), _) => m.chars().take(5).collect(),
                            (None, _) => "—".to_string(),
                        };
                        let color = if *broken {
                            theme::method_color("DELETE", dark)
                        } else {
                            theme::method_color(method.as_deref().unwrap_or(""), dark)
                        };
                        div()
                            .w(px(44.))
                            .text_size(px(10.5))
                            .text_color(color)
                            .child(label)
                    }
                };

                Some(
                    h_flex()
                        .id(index)
                        .w_full()
                        .h(px(28.))
                        .pl(px(8. + 14. * row.depth.min(12) as f32))
                        .pr_2()
                        .gap_1()
                        .items_center()
                        .cursor_pointer()
                        .when(active, |this| this.bg(selected))
                        .when(!active, |this| this.hover(move |s| s.bg(hover)))
                        .child(lead.flex_shrink_0())
                        .child(div().flex_1().min_w_0().truncate().child(row.name.clone()))
                        .when(edited, |this| {
                            this.child(div().text_color(muted).child("•"))
                        })
                        .on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.click_row(index, window, cx)
                            }),
                        )
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        v_flex().size_full().bg(cx.theme().sidebar).py_1().child(
            uniform_list("tree", self.rows.len(), move |range, _, cx| {
                this.update(cx, |this, cx| this.tree_rows(range, cx))
            })
            .flex_1(),
        )
    }

    fn main_area(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let panel = self.active_panel();
        v_flex().size_full().map(|this| match panel {
            Some(panel) => this.child(panel),
            None => {
                let empty = if self.collection.is_none() {
                    "Open a Bruno collection folder to begin."
                } else {
                    "Choose a request in the sidebar."
                };
                this.items_center()
                    .justify_center()
                    .gap_3()
                    .child(div().text_color(muted).child(empty))
                    .when(self.collection.is_none(), |this| {
                        this.child(
                            Button::new("open")
                                .primary()
                                .label("Open folder…")
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.pick_folder(window, cx)),
                                ),
                        )
                    })
            }
        })
    }

    fn bottom_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = self.dark;
        h_flex()
            .h(px(30.))
            .flex_shrink_0()
            .px_2()
            .gap_2()
            .items_center()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                Button::new("theme")
                    .ghost()
                    .xsmall()
                    .icon(if dark { IconName::Sun } else { IconName::Moon })
                    .label(if dark { "Light" } else { "Dark" })
                    .on_click(cx.listener(move |this, _, _, cx| this.set_dark(!dark, cx))),
            )
            .child(
                Button::new("settings")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Settings)
                    .label("Settings")
                    .disabled(true),
            )
            .children(self.message.clone().map(|message| {
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(cx.theme().muted_foreground)
                    .child(message)
            }))
    }
}

impl Render for BrussoApp {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .font_family(cx.theme().font_family.clone())
            .text_size(cx.theme().font_size)
            .child(self.top_bar(cx))
            .child(
                div().flex_1().min_h_0().child(
                    h_resizable("main")
                        .child(
                            resizable_panel()
                                .size(px(260.))
                                .size_range(px(180.)..px(480.))
                                .child(self.sidebar(cx)),
                        )
                        .child(resizable_panel().child(self.main_area(cx))),
                ),
            )
            .child(self.bottom_bar(cx))
    }
}
