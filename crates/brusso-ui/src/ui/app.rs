//! The window: top bar, sidebar, the open tabs and the bottom bar.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use gpui::{
    div, prelude::FluentBuilder as _, px, uniform_list, AnyWindowHandle, App, AppContext as _,
    Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions,
    Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    h_flex, h_resizable,
    input::{Input, InputEvent, InputState},
    menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem},
    resizable_panel, v_flex, ActiveTheme as _, IconName, Sizable as _, WindowExt as _,
};

use super::{
    dialogs,
    environments::{EnvEditor, Saved},
    request::{FileKind, Reload, RequestPanel},
    run_view::{Open, RunView},
    session::Session,
    settings, theme, CloseTab, NewRequest, SaveRequest, SendRequest,
};
use crate::collection::{self, Collection, Row, RowKind};
use brusso_run::edit;

/// What one tab shows.
#[derive(Clone, PartialEq, Eq)]
enum TabKey {
    /// A request, `folder.bru` or `collection.bru`.
    File(PathBuf),
    Environments,
    Runner,
}

/// Something chosen from a menu of the tree.
#[derive(Clone, Copy)]
enum Command {
    NewRequest,
    NewFolder,
    Settings,
    Run,
    Rename,
    Duplicate,
    Delete,
}

pub struct BrussoApp {
    session: Entity<Session>,
    collection: Option<Collection>,
    collapsed: HashSet<PathBuf>,
    rows: Vec<Row>,
    search: Entity<InputState>,
    /// Kept while their tab is open.
    panels: HashMap<PathBuf, Entity<RequestPanel>>,
    tabs: Vec<TabKey>,
    active: Option<TabKey>,
    environments: Option<Entity<EnvEditor>>,
    runner: Option<Entity<RunView>>,
    message: Option<String>,
    _subscriptions: Vec<Subscription>,
}

/// Runs `run` on the window's view. Registered globally, so the shortcuts work
/// wherever the focus is, or with no focus at all.
fn on_action<A: gpui::Action>(
    view: &Entity<BrussoApp>,
    window: AnyWindowHandle,
    cx: &mut App,
    run: fn(&mut BrussoApp, &mut Window, &mut Context<BrussoApp>),
) {
    let view = view.downgrade();
    cx.on_action(move |_: &A, cx| {
        let view = view.clone();
        // The window is busy dispatching the keystroke right now.
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                if window.has_active_dialog(cx) {
                    return;
                }
                if let Some(view) = view.upgrade() {
                    view.update(cx, |view, cx| run(view, window, cx));
                }
            });
        });
    });
}

pub fn bind_actions(view: &Entity<BrussoApp>, window: AnyWindowHandle, cx: &mut App) {
    on_action::<SendRequest>(view, window, cx, |this, window, cx| {
        if let Some(panel) = this.active_panel() {
            panel.update(cx, |panel, cx| panel.send(window, cx));
        }
    });
    on_action::<SaveRequest>(view, window, cx, |this, _, cx| this.save_active(cx));
    on_action::<CloseTab>(view, window, cx, |this, window, cx| {
        if let Some(tab) = this.active.clone() {
            this.close_tab(tab, window, cx);
        }
    });
    on_action::<NewRequest>(view, window, cx, |this, window, cx| {
        if let Some(root) = this.root() {
            this.command(Command::NewRequest, root, window, cx);
        }
    });
}

/// Closing the window with edits that are not on disk asks first.
pub fn guard_close(view: &Entity<BrussoApp>, window: &mut Window, cx: &mut App) {
    let view = view.downgrade();
    window.on_window_should_close(cx, move |window, cx| {
        let Some(view) = view.upgrade() else {
            return true;
        };
        let unsaved = view.read(cx).unsaved_names(cx);
        if unsaved.is_empty() {
            return true;
        }
        // Closing again while the question is open must not stack another.
        if !window.has_active_dialog(cx) {
            ask_before_closing(view, unsaved, window, cx);
        }
        false
    });
}

fn ask_before_closing(
    view: Entity<BrussoApp>,
    mut names: Vec<String>,
    window: &mut Window,
    cx: &mut App,
) {
    const SHOWN: usize = 5;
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
    pub fn new(folder: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let session = cx.new(|_| Session::new());
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let subscriptions = vec![cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.refresh_rows(cx);
                cx.notify();
            }
        })];
        let settings = session.read(cx).settings.clone();
        theme::apply(settings.dark, cx);
        let message = session.read(cx).client_error.clone();
        let mut this = BrussoApp {
            session,
            collection: None,
            collapsed: HashSet::new(),
            rows: Vec::new(),
            search,
            panels: HashMap::new(),
            tabs: Vec::new(),
            active: None,
            environments: None,
            runner: None,
            message,
            _subscriptions: subscriptions,
        };
        // Without an argument the last collection comes back.
        let folder = folder.or_else(|| settings.recent.first().filter(|p| p.is_dir()).cloned());
        if let Some(folder) = folder {
            this.open_collection(folder, cx);
        }
        this
    }

    fn root(&self) -> Option<PathBuf> {
        self.collection.as_ref().map(|c| c.root.clone())
    }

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

    fn unsaved_names(&self, cx: &App) -> Vec<String> {
        let mut names: Vec<String> = self.unsaved(cx).iter().map(|p| p.read(cx).name()).collect();
        if self
            .environments
            .as_ref()
            .is_some_and(|e| e.read(cx).is_edited())
        {
            names.push("environment".to_string());
        }
        names
    }

    /// Saves every edit. If one cannot be saved it is opened, so its error can
    /// be read, and `false` is returned.
    fn save_all(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(editor) = self.environments.clone() {
            if editor.read(cx).is_edited() && !editor.update(cx, |e, cx| e.save(cx)) {
                self.active = Some(TabKey::Environments);
                cx.notify();
                return false;
            }
        }
        for panel in self.unsaved(cx) {
            panel.update(cx, |panel, cx| panel.save(false, cx));
        }
        let Some(failed) = self.unsaved(cx).first().cloned() else {
            return true;
        };
        self.active = Some(TabKey::File(failed.read(cx).path().to_path_buf()));
        self.message = Some("Not closed: a file could not be saved.".to_string());
        cx.notify();
        false
    }

    fn save_active(&mut self, cx: &mut Context<Self>) {
        match (&self.active, &self.environments) {
            (Some(TabKey::Environments), Some(editor)) => {
                editor.update(cx, |editor, cx| {
                    editor.save(cx);
                });
            }
            _ => {
                if let Some(panel) = self.active_panel() {
                    panel.update(cx, |panel, cx| panel.save(false, cx));
                }
            }
        }
    }

    fn open_collection(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        if !self.unsaved_names(cx).is_empty() {
            self.message = Some("Save or close the edited tabs before switching.".to_string());
            cx.notify();
            return;
        }
        match Collection::open(&folder) {
            Err(error) => {
                self.message = Some(format!("Cannot open {}: {error}", folder.display()));
            }
            Ok(collection) => {
                self.session.update(cx, |session, _| {
                    session.root = Some(collection.root.clone());
                    session.collection_name = collection.name.clone();
                    session.env_name = None;
                    session.environment = None;
                    session.state.clear();
                    session.settings.remember(&collection.root);
                    let _ = session.store.save_settings(&session.settings);
                });
                self.collection = Some(collection);
                self.panels.clear();
                self.tabs.clear();
                self.active = None;
                self.environments = None;
                self.runner = None;
                self.collapsed.clear();
                self.message = None;
                self.refresh_rows(cx);
            }
        }
        cx.notify();
    }

    /// Reads the tree and the environments again.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root() else { return };
        match Collection::open(&root) {
            Ok(collection) => {
                let current = self.session.read(cx).env_name.clone();
                let environment = collection
                    .environments
                    .iter()
                    .find(|e| Some(&e.name) == current.as_ref())
                    .cloned();
                self.session.update(cx, |session, _| {
                    session.env_name = environment.as_ref().map(|e| e.name.clone());
                    session.environment = environment.map(|e| e.environment);
                });
                self.collection = Some(collection);
                self.refresh_rows(cx);
            }
            Err(error) => self.message = Some(error.to_string()),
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

    /// Asks for a name, then for the folder to create the collection in.
    fn new_collection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        dialogs::prompt(
            "New collection",
            String::new(),
            "Choose folder…",
            window,
            cx,
            move |name, window, cx| {
                this.update(cx, |_, cx| {
                    let paths = cx.prompt_for_paths(PathPromptOptions {
                        files: false,
                        directories: true,
                        multiple: false,
                        prompt: None,
                    });
                    cx.spawn_in(window, async move |this, cx| {
                        let picked = paths.await;
                        let _ = this.update(cx, |this, cx| {
                            let parent = match picked {
                                Ok(Ok(Some(mut paths))) if !paths.is_empty() => paths.remove(0),
                                Ok(Ok(_)) => return,
                                _ => {
                                    this.message =
                                        Some("The folder picker is not available.".to_string());
                                    cx.notify();
                                    return;
                                }
                            };
                            match edit::new_collection(&parent, &name) {
                                Ok(folder) => this.open_collection(folder, cx),
                                Err(error) => {
                                    this.message = Some(error.to_string());
                                    cx.notify();
                                }
                            }
                        });
                    })
                    .detach();
                });
            },
        );
    }

    fn select_environment(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let environment = index
            .and_then(|i| self.collection.as_ref()?.environments.get(i))
            .cloned();
        self.session.update(cx, |session, _| {
            session.env_name = environment.as_ref().map(|e| e.name.clone());
            session.environment = environment.map(|e| e.environment);
        });
        cx.notify();
    }

    fn refresh_rows(&mut self, cx: &App) {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let Some(collection) = &self.collection else {
            self.rows.clear();
            return;
        };
        if query.is_empty() {
            self.rows = collection.rows(&self.collapsed);
            return;
        }
        // Matching requests with the folders that lead to them.
        let all = collection.rows(&HashSet::new());
        let matches: Vec<PathBuf> = all
            .iter()
            .filter(|row| row.name.to_lowercase().contains(&query))
            .map(|row| row.path.clone())
            .collect();
        self.rows = all
            .into_iter()
            .filter(|row| {
                matches
                    .iter()
                    .any(|m| m.starts_with(&row.path) || row.path.starts_with(m))
            })
            .collect();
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
                self.refresh_rows(cx);
                cx.notify();
            }
            RowKind::Request { .. } => self.open_file(row.path, FileKind::Request, window, cx),
        }
    }

    fn load_panel(
        &mut self,
        path: PathBuf,
        kind: FileKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Entity<RequestPanel>, String> {
        let (source, doc) = collection::read_source(&path)?;
        let session = self.session.clone();
        let file = path.clone();
        let panel = cx.new(|cx| RequestPanel::new(session, kind, file, source, doc, window, cx));
        // The tree and the tabs show the method and the edit marker.
        cx.observe(&panel, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&panel, window, |this, panel, _: &Reload, window, cx| {
            let (path, kind) = {
                let panel = panel.read(cx);
                (panel.path().to_path_buf(), panel.kind())
            };
            if let Err(error) = this.load_panel(path, kind, window, cx) {
                // The edits stay: there is nothing to replace them with.
                this.message = Some(format!("Cannot reload: {error}"));
            }
            cx.notify();
        })
        .detach();
        self.panels.insert(path, panel.clone());
        Ok(panel)
    }

    fn show(&mut self, tab: TabKey, cx: &mut Context<Self>) {
        if !self.tabs.contains(&tab) {
            self.tabs.push(tab.clone());
        }
        self.active = Some(tab);
        cx.notify();
    }

    fn open_file(
        &mut self,
        path: PathBuf,
        kind: FileKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.panels.contains_key(&path) {
            match self.load_panel(path.clone(), kind, window, cx) {
                Ok(panel) => panel.update(cx, |panel, cx| panel.focus(window, cx)),
                Err(error) => {
                    self.message = Some(format!("{}: {error}", path.display()));
                    cx.notify();
                    return;
                }
            }
        }
        self.message = None;
        self.show(TabKey::File(path), cx);
    }

    fn open_environments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.collection.is_none() {
            return;
        }
        if self.environments.is_none() {
            let session = self.session.clone();
            let editor = cx.new(|cx| EnvEditor::new(session, window, cx));
            cx.observe(&editor, |_, _, cx| cx.notify()).detach();
            cx.subscribe(&editor, |this, _, _: &Saved, cx| this.refresh(cx))
                .detach();
            self.environments = Some(editor);
        }
        self.show(TabKey::Environments, cx);
    }

    fn open_runner(
        &mut self,
        folder: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.collection.is_none() {
            return;
        }
        if self.runner.is_none() {
            let session = self.session.clone();
            let runner = cx.new(|_| RunView::new(session));
            cx.subscribe_in(&runner, window, |this, _, open: &Open, window, cx| {
                this.open_file(open.0.clone(), FileKind::Request, window, cx)
            })
            .detach();
            self.runner = Some(runner);
        }
        if let Some(runner) = &self.runner {
            runner.update(cx, |runner, cx| runner.choose(folder, cx));
        }
        self.show(TabKey::Runner, cx);
    }

    fn forget_tab(&mut self, tab: &TabKey, cx: &mut Context<Self>) {
        let Some(at) = self.tabs.iter().position(|t| t == tab) else {
            return;
        };
        self.tabs.remove(at);
        match tab {
            TabKey::File(path) => {
                self.panels.remove(path);
            }
            TabKey::Environments => self.environments = None,
            TabKey::Runner => self.runner = None,
        }
        if self.active.as_ref() == Some(tab) {
            self.active = self
                .tabs
                .get(at.min(self.tabs.len().saturating_sub(1)))
                .cloned();
        }
        cx.notify();
    }

    /// Closes a tab, asking first if it has edits.
    fn close_tab(&mut self, tab: TabKey, window: &mut Window, cx: &mut Context<Self>) {
        let edited = match &tab {
            TabKey::File(path) => self
                .panels
                .get(path)
                .is_some_and(|p| p.read(cx).is_edited()),
            TabKey::Environments => self
                .environments
                .as_ref()
                .is_some_and(|e| e.read(cx).is_edited()),
            TabKey::Runner => false,
        };
        if !edited {
            self.forget_tab(&tab, cx);
            return;
        }
        let this = cx.entity();
        dialogs::confirm(
            "Unsaved changes",
            "Close this tab and lose its changes? Use Ctrl+S first to keep them.",
            "Close without saving",
            window,
            cx,
            move |_, cx| this.update(cx, |this, cx| this.forget_tab(&tab, cx)),
        );
    }

    /// Whether something at or under `path` has edits.
    fn edited_under(&self, path: &Path, cx: &App) -> bool {
        self.panels
            .iter()
            .any(|(file, panel)| file.starts_with(path) && panel.read(cx).is_edited())
    }

    /// Closes the tabs of files at or under `path`.
    fn close_under(&mut self, path: &Path, cx: &mut Context<Self>) {
        let gone: Vec<TabKey> = self
            .tabs
            .iter()
            .filter(|t| matches!(t, TabKey::File(file) if file.starts_with(path)))
            .cloned()
            .collect();
        for tab in gone {
            self.forget_tab(&tab, cx);
        }
    }

    fn report(&mut self, result: std::io::Result<()>, cx: &mut Context<Self>) {
        self.message = result.err().map(|e| e.to_string());
        self.refresh(cx);
    }

    /// Runs a menu entry on `path`, a request or a folder.
    fn command(
        &mut self,
        command: Command,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root() else { return };
        let this = cx.entity();
        match command {
            Command::NewRequest | Command::NewFolder => {
                let request = matches!(command, Command::NewRequest);
                dialogs::prompt(
                    if request { "New request" } else { "New folder" },
                    String::new(),
                    "Create",
                    window,
                    cx,
                    move |name, window, cx| {
                        this.update(cx, |this, cx| {
                            this.collapsed.remove(&path);
                            let created = if request {
                                edit::new_request(&path, &name)
                            } else {
                                edit::new_folder(&path, &name)
                            };
                            match created {
                                Ok(file) => {
                                    this.report(Ok(()), cx);
                                    if request {
                                        this.open_file(file, FileKind::Request, window, cx);
                                    }
                                }
                                Err(error) => this.report(Err(error), cx),
                            }
                        })
                    },
                );
            }
            Command::Settings => {
                let is_root = path == root;
                match edit::settings_file(&path, is_root) {
                    Ok(file) => {
                        let kind = if is_root {
                            FileKind::Collection
                        } else {
                            FileKind::Folder
                        };
                        self.open_file(file, kind, window, cx);
                    }
                    Err(error) => self.report(Err(error), cx),
                }
            }
            Command::Run => {
                if path.is_dir() {
                    let folder = (path != root).then_some(path);
                    self.open_runner(folder, window, cx);
                    if let Some(runner) = &self.runner {
                        runner.update(cx, |runner, cx| runner.run(cx));
                    }
                } else {
                    self.open_file(path, FileKind::Request, window, cx);
                    if let Some(panel) = self.active_panel() {
                        panel.update(cx, |panel, cx| panel.send(window, cx));
                    }
                }
            }
            Command::Rename | Command::Delete | Command::Duplicate
                if self.edited_under(&path, cx) =>
            {
                self.message = Some("Save or close the edited tabs first.".to_string());
                cx.notify();
            }
            Command::Duplicate => match edit::duplicate(&path) {
                Ok(copy) => {
                    self.report(Ok(()), cx);
                    self.open_file(copy, FileKind::Request, window, cx);
                }
                Err(error) => self.report(Err(error), cx),
            },
            Command::Rename => {
                let current = self
                    .rows
                    .iter()
                    .find(|r| r.path == path)
                    .map(|r| r.name.clone())
                    .unwrap_or_default();
                dialogs::prompt(
                    "Rename",
                    current,
                    "Rename",
                    window,
                    cx,
                    move |name, _, cx| {
                        this.update(cx, |this, cx| {
                            this.close_under(&path, cx);
                            let renamed = edit::rename(&path, &name).map(|_| ());
                            this.report(renamed, cx);
                        })
                    },
                );
            }
            Command::Delete => {
                let what = if path.is_dir() {
                    "the folder and everything in it"
                } else {
                    "the file"
                };
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                dialogs::confirm(
                    "Delete",
                    format!("Delete `{name}`: {what}? This cannot be undone."),
                    "Delete",
                    window,
                    cx,
                    move |_, cx| {
                        this.update(cx, |this, cx| {
                            this.close_under(&path, cx);
                            let deleted = edit::delete(&root, &path);
                            this.report(deleted, cx);
                        })
                    },
                );
            }
        }
    }

    fn active_panel(&self) -> Option<Entity<RequestPanel>> {
        match &self.active {
            Some(TabKey::File(path)) => self.panels.get(path).cloned(),
            _ => None,
        }
    }

    fn set_dark(&mut self, dark: bool, cx: &mut Context<Self>) {
        self.session.update(cx, |session, _| {
            session.settings.dark = dark;
            let _ = session.store.save_settings(&session.settings);
        });
        theme::apply(dark, cx);
        cx.notify();
    }

    fn top_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let name = self
            .collection
            .as_ref()
            .map_or("No collection".to_string(), |c| c.name.clone());
        let recent = self.session.read(cx).settings.recent.clone();
        let current = self.root();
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
                let open = this.clone();
                let new = this.clone();
                menu.item(
                    PopupMenuItem::new("Open folder…").on_click(move |_, window, cx| {
                        open.update(cx, |this, cx| this.pick_folder(window, cx))
                    }),
                )
                .item(
                    PopupMenuItem::new("New collection…").on_click(move |_, window, cx| {
                        new.update(cx, |this, cx| this.new_collection(window, cx))
                    }),
                )
            });

        let this = cx.entity();
        let selected = self.session.read(cx).env_name.clone();
        let environments: Vec<String> = self
            .collection
            .iter()
            .flat_map(|c| c.environments.iter().map(|e| e.name.clone()))
            .collect();
        let label = selected
            .clone()
            .unwrap_or_else(|| "No Environment".to_string());
        let environment_menu = Button::new("environment")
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
                    let this = this.clone();
                    let checked = selected == name;
                    menu = menu.item(
                        PopupMenuItem::new(name.unwrap_or_else(|| "No Environment".into()))
                            .checked(checked)
                            .on_click(move |_, _, cx| {
                                this.update(cx, |this, cx| this.select_environment(index, cx))
                            }),
                    );
                }
                let this = this.clone();
                menu.item(
                    PopupMenuItem::new("Configure…").on_click(move |_, window, cx| {
                        this.update(cx, |this, cx| this.open_environments(window, cx))
                    }),
                )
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
                        .on_click(
                            cx.listener(|this, _, window, cx| this.open_runner(None, window, cx)),
                        ),
                ),
            )
    }

    fn tree_menu(
        view: Entity<Self>,
        path: PathBuf,
        folder: bool,
        mut menu: PopupMenu,
    ) -> PopupMenu {
        let entries: &[(&str, Command)] = if folder {
            &[
                ("New request", Command::NewRequest),
                ("New folder", Command::NewFolder),
                ("Run folder", Command::Run),
                ("Folder settings", Command::Settings),
                ("Rename", Command::Rename),
                ("Delete", Command::Delete),
            ]
        } else {
            &[
                ("Send", Command::Run),
                ("Rename", Command::Rename),
                ("Duplicate", Command::Duplicate),
                ("Delete", Command::Delete),
            ]
        };
        for &(label, command) in entries {
            let view = view.clone();
            let path = path.clone();
            menu = menu.item(PopupMenuItem::new(label).on_click(move |_, window, cx| {
                view.update(cx, |this, cx| {
                    this.command(command, path.clone(), window, cx)
                })
            }));
        }
        menu
    }

    fn tree_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let dark = cx.theme().is_dark();
        let hover = cx.theme().list_hover;
        let selected = cx.theme().list_active;
        let muted = cx.theme().muted_foreground;
        let view = cx.entity();
        let active_file = match &self.active {
            Some(TabKey::File(path)) => Some(path),
            _ => None,
        };
        range
            .filter_map(|index| {
                let row = self.rows.get(index)?;
                let active = active_file == Some(&row.path);
                let panel = self.panels.get(&row.path).map(|p| p.read(cx));
                let edited = panel.is_some_and(|p| p.is_edited());
                let folder = matches!(row.kind, RowKind::Folder { .. });

                let lead = match &row.kind {
                    RowKind::Folder { open } => div().w(px(14.)).child(if *open {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    }),
                    RowKind::Request { method, broken } => {
                        // An edited method shows before it is saved.
                        let method = panel.and_then(|p| p.method()).or(method.clone());
                        badge(method.as_deref(), *broken, dark).w(px(44.))
                    }
                };

                let (view, path) = (view.clone(), row.path.clone());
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
                        .context_menu(move |menu, _, _| {
                            Self::tree_menu(view.clone(), path.clone(), folder, menu)
                        })
                        .into_any_element(),
                )
            })
            .collect()
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let muted = cx.theme().muted_foreground;
        let action = |id: &'static str,
                      icon: IconName,
                      tip: &'static str,
                      command: Command,
                      cx: &mut Context<Self>| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(icon)
                .tooltip(tip)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(root) = this.root() {
                        this.command(command, root, window, cx);
                    }
                }))
        };
        let header = self.collection.as_ref().map(|collection| {
            h_flex()
                .px_2()
                .gap_1()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(muted)
                        .child(collection.name.to_uppercase()),
                )
                .child(action(
                    "add-request",
                    IconName::Plus,
                    "New request (Ctrl+N)",
                    Command::NewRequest,
                    cx,
                ))
                .child(action(
                    "add-folder",
                    IconName::Folder,
                    "New folder",
                    Command::NewFolder,
                    cx,
                ))
                .child(action(
                    "collection-settings",
                    IconName::Settings2,
                    "Collection settings",
                    Command::Settings,
                    cx,
                ))
        });
        v_flex()
            .size_full()
            .bg(cx.theme().sidebar)
            .py_1()
            .gap_1()
            .when(self.collection.is_some(), |this| {
                this.child(div().px_2().child(Input::new(&self.search).small()))
            })
            .children(header)
            .child(
                uniform_list("tree", self.rows.len(), move |range, _, cx| {
                    this.update(cx, |this, cx| this.tree_rows(range, cx))
                })
                .flex_1(),
            )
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
            };
            let (open, close) = (tab.clone(), tab.clone());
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
                .border_r_1()
                .border_color(border)
                .border_b_2()
                .when(active, |this| this.bg(accent.opacity(0.14)))
                .when(!active, |this| this.text_color(muted))
                .children(method.map(|m| badge(Some(&m), false, dark)))
                .child(div().min_w_0().truncate().child(name))
                .when(edited, |this| this.child("•"))
                .child(
                    Button::new(("close-tab", index))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_tab(close.clone(), window, cx)
                        })),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.show(open.clone(), cx)))
        });
        h_flex()
            .id("tabs")
            .h(px(32.))
            .flex_shrink_0()
            .overflow_x_scroll()
            .border_b_1()
            .border_color(border)
            .children(tabs.collect::<Vec<_>>())
    }

    fn main_area(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let content = match &self.active {
            Some(TabKey::File(path)) => self.panels.get(path).map(|p| p.clone().into_any_element()),
            Some(TabKey::Environments) => self
                .environments
                .as_ref()
                .map(|e| e.clone().into_any_element()),
            Some(TabKey::Runner) => self.runner.as_ref().map(|r| r.clone().into_any_element()),
            None => None,
        };
        v_flex()
            .size_full()
            .when(!self.tabs.is_empty(), |this| this.child(self.tab_bar(cx)))
            .map(|this| match content {
                Some(content) => this.child(div().flex_1().min_h_0().child(content)),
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
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.pick_folder(window, cx)
                                    })),
                            )
                            .child(
                                Button::new("new-collection")
                                    .outline()
                                    .label("New collection…")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.new_collection(window, cx)
                                    })),
                            )
                        })
                }
            })
    }

    fn bottom_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = cx.theme().is_dark();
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
                    .on_click(cx.listener(|this, _, window, cx| {
                        let view = cx.entity();
                        settings::open(this.session.clone(), window, cx, move |problem, cx| {
                            view.update(cx, |this, cx| {
                                this.message = Some(problem);
                                cx.notify();
                            })
                        });
                    })),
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

/// The colored method label.
fn badge(method: Option<&str>, broken: bool, dark: bool) -> gpui::Div {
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
    div().text_size(px(10.5)).text_color(color).child(label)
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
