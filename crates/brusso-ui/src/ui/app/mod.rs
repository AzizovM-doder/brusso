//! The window's state and what can be done with it. Drawing is split between
//! `chrome` (title and status bar), `sidebar` and `main_area`.

mod chrome;
mod devtools;
mod env_selector;
mod main_area;
mod sidebar;
mod start_page;

use crate::ui::bruno::BrunoDialog as _;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use gpui::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, ParentElement as _, PathPromptOptions,
    Subscription, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    input::{InputEvent, InputState},
    WindowExt as _,
};

use super::{
    app_view::AppView,
    dialogs, docs,
    environments::{EnvEditor, Saved},
    git, mock, network, new_request, port,
    request::{FileKind, Reload, RequestPanel, VariablesChanged},
    run_view::{Open, RunView},
    secret_manager,
    session::Session,
    settings, theme, tools, About, CloseAllTabs, CloseTab, CloseWindow, DeveloperTools,
    Documentation, EditEnvironments, FullScreen, GlobalSearch, ImportCollection, Minimize,
    MoveTabLeft, MoveTabRight, NewRequest, NextTab, OpenCollection, OpenInTerminal, Preferences,
    Prettify, PreviousTab, Quit, ReopenTab, SaveAll, SaveRequest, SearchSidebar, SelectTab,
    SendRequest, ToggleOrientation, ToggleSidebar, ZoomIn, ZoomOut, ZoomReset,
};
use crate::collection::{self, Collection, Row, RowKind};
use brusso_run::{config::ThemeChoice, discover, edit};

const SAVE_ENVIRONMENT_FIRST: &str = "Save the environment before changing collections.";

/// What one tab shows.
#[derive(Clone, PartialEq, Eq)]
enum TabKey {
    /// A request, `folder.bru` or `collection.bru`.
    File(PathBuf),
    Environments,
    Runner,
    Preferences,
    /// The Git UI of a collection, by its folder.
    Git(PathBuf),
    /// The code of an App, of a request or of its own.
    App(PathBuf),
}

/// Something chosen from a menu of the tree.
#[derive(Clone, Copy, PartialEq)]
enum Command {
    /// Takes a collection out of the sidebar.
    Close,
    NewRequest,
    NewFolder,
    Settings,
    Network,
    Docs,
    Git,
    Mock,
    Secrets,
    App,
    NewApp,
    Run,
    Rename,
    Duplicate,
    Delete,
    Copy,
    Paste,
    Code,
    Examples,
    Reveal,
    Terminal,
    Collapse,
    Export,
}

pub struct BrussoApp {
    session: Entity<Session>,
    /// The collection of the active tab, which requests run in.
    collection: Option<Collection>,
    /// Every collection in the sidebar, in its order.
    collections: Vec<Collection>,
    collapsed: HashSet<PathBuf>,
    rows: Vec<Row>,
    search: Entity<InputState>,
    /// Kept while their tab is open.
    panels: HashMap<PathBuf, Entity<RequestPanel>>,
    tabs: Vec<TabKey>,
    active: Option<TabKey>,
    /// The tab a single click of the tree opened: the next one takes its
    /// place, unless it was double-clicked or edited.
    preview: Option<TabKey>,
    /// The order of the sidebar's collections: A-Z, Z-A, or as opened.
    sorted: Option<bool>,
    environments: Option<Entity<EnvEditor>>,
    runner: Option<Entity<RunView>>,
    preferences: Option<Entity<settings::Preferences>>,
    /// Kept while their tab is open.
    apps: HashMap<PathBuf, Entity<AppView>>,
    gits: HashMap<PathBuf, Entity<git::GitView>>,
    /// The mock server window of each collection it was opened for.
    mocks: HashMap<PathBuf, Entity<mock::MockView>>,
    message: Option<String>,
    search_open: bool,
    devtools: devtools::DevTools,
    /// The environment panel: whether it is open, which tab it shows and the
    /// text that narrows its list.
    env_open: bool,
    env_global_tab: bool,
    env_search: Entity<InputState>,
    /// Where a dragged line of the tree would land.
    drop_at: Option<(PathBuf, sidebar::Zone)>,
    /// The request or folder that "Copy" took, for "Paste".
    copied: Option<PathBuf>,
    /// Files whose tabs were closed, newest last.
    closed: Vec<(PathBuf, FileKind)>,
    _subscriptions: Vec<Subscription>,
}

/// Runs `run` on the window's view. Registered globally, so the shortcuts work
/// wherever the focus is, or with no focus at all.
fn on_action<A: gpui::Action + Clone>(
    view: &Entity<BrussoApp>,
    window: AnyWindowHandle,
    cx: &mut App,
    run: fn(&mut BrussoApp, &A, &mut Window, &mut Context<BrussoApp>),
) {
    let view = view.downgrade();
    cx.on_action(move |action: &A, cx| {
        let view = view.clone();
        let action = action.clone();
        // The window is busy dispatching the keystroke right now.
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                if window.has_active_dialog(cx) {
                    return;
                }
                if let Some(view) = view.upgrade() {
                    view.update(cx, |view, cx| run(view, &action, window, cx));
                }
            });
        });
    });
}

pub fn bind_actions(view: &Entity<BrussoApp>, window: AnyWindowHandle, cx: &mut App) {
    on_action::<SendRequest>(view, window, cx, |this, _, window, cx| {
        if let Some(panel) = this.active_panel() {
            panel.update(cx, |panel, cx| panel.send(window, cx));
        }
    });
    on_action::<SaveRequest>(view, window, cx, |this, _, _, cx| this.save_active(cx));
    on_action::<SaveAll>(view, window, cx, |this, _, _, cx| {
        if this.save_all(cx) {
            this.message = None;
            cx.notify();
        }
    });
    on_action::<CloseTab>(view, window, cx, |this, _, window, cx| {
        if let Some(tab) = this.active.clone() {
            this.close_tab(tab, window, cx);
        }
    });
    on_action::<CloseAllTabs>(view, window, cx, |this, _, _, cx| {
        if !this.unsaved_names(cx).is_empty() {
            this.message = Some("Save or close the edited tabs first.".to_string());
            cx.notify();
            return;
        }
        for tab in this.tabs.clone() {
            this.forget_tab(&tab, cx);
        }
    });
    on_action::<ReopenTab>(view, window, cx, |this, _, window, cx| {
        while let Some((path, kind)) = this.closed.pop() {
            if path.is_file() {
                this.open_file(path, kind, window, cx);
                break;
            }
        }
    });
    on_action::<NextTab>(view, window, cx, |this, _, _, cx| this.step_tab(1, cx));
    on_action::<PreviousTab>(view, window, cx, |this, _, _, cx| {
        this.step_tab(this.tabs.len().saturating_sub(1), cx)
    });
    on_action::<SelectTab>(view, window, cx, |this, action, _, cx| {
        // Nine means the last one, as in Bruno and in browsers.
        let tab = if action.0 == 9 {
            this.tabs.last()
        } else {
            this.tabs.get(action.0.saturating_sub(1))
        };
        if let Some(tab) = tab.cloned() {
            this.show(tab, cx);
        }
    });
    on_action::<NewRequest>(view, window, cx, |this, _, window, cx| {
        if let Some(root) = this.root() {
            this.new_request(root, window, cx);
        }
    });
    on_action::<ToggleSidebar>(view, window, cx, |this, _, _, cx| this.toggle_sidebar(cx));
    on_action::<ToggleOrientation>(view, window, cx, |this, _, _, cx| {
        this.toggle_orientation(cx)
    });
    on_action::<Prettify>(view, window, cx, |this, _, window, cx| {
        if let Some(panel) = this.active_panel() {
            panel.update(cx, |panel, cx| panel.prettify(window, cx));
        }
    });
    on_action::<SearchSidebar>(view, window, cx, |this, _, window, cx| {
        this.search_open = false;
        this.toggle_search(window, cx);
    });
    on_action::<EditEnvironments>(view, window, cx, |this, _, window, cx| {
        this.open_environments(window, cx)
    });
    on_action::<Preferences>(view, window, cx, |this, _, window, cx| {
        this.open_settings(window, cx)
    });
    on_action::<ZoomIn>(view, window, cx, |this, _, window, cx| {
        this.zoom(1, window, cx)
    });
    on_action::<ZoomOut>(view, window, cx, |this, _, window, cx| {
        this.zoom(-1, window, cx)
    });
    on_action::<ZoomReset>(view, window, cx, |this, _, window, cx| {
        this.zoom(0, window, cx)
    });
    on_action::<GlobalSearch>(view, window, cx, |this, _, window, cx| {
        this.open_search(window, cx)
    });
    on_action::<MoveTabLeft>(view, window, cx, |this, _, _, cx| this.move_tab(-1, cx));
    on_action::<MoveTabRight>(view, window, cx, |this, _, _, cx| this.move_tab(1, cx));
    on_action::<ImportCollection>(view, window, cx, |this, _, window, cx| {
        this.import_file(window, cx)
    });
    on_action::<OpenInTerminal>(view, window, cx, |this, _, window, cx| {
        if let Some(root) = this.root() {
            this.open_terminal_at(root, window, cx);
        }
    });
    on_action::<OpenCollection>(view, window, cx, |this, _, window, cx| {
        this.pick_folder(window, cx)
    });
    on_action::<DeveloperTools>(view, window, cx, |this, _, _, cx| this.toggle_devtools(cx));
    on_action::<FullScreen>(view, window, cx, |_, _, window, _| {
        window.toggle_fullscreen()
    });
    on_action::<Minimize>(view, window, cx, |_, _, window, _| window.minimize_window());
    on_action::<About>(view, window, cx, |this, _, _, cx| this.about(cx));
    on_action::<Documentation>(view, window, cx, |_, _, _, cx| cx.open_url(DOCUMENTATION));
    on_close::<Quit>(view, window, cx);
    on_close::<CloseWindow>(view, window, cx);
}

/// Quitting asks about unsaved edits, as the window's close button does.
fn on_close<A: gpui::Action>(view: &Entity<BrussoApp>, window: AnyWindowHandle, cx: &mut App) {
    let view = view.downgrade();
    cx.on_action(move |_: &A, cx| {
        let view = view.clone();
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| {
                if let Some(view) = view.upgrade() {
                    request_close(&view, window, cx);
                }
            });
        });
    });
}

const DOCUMENTATION: &str = "https://github.com/AzizovM-doder/brusso#readme";

/// The close button of the title bar, which does not pass through the
/// window's own close question.
fn request_close(view: &Entity<BrussoApp>, window: &mut Window, cx: &mut App) {
    let unsaved = view.read(cx).unsaved_names(cx);
    if unsaved.is_empty() {
        window.remove_window();
    } else if !window.has_active_dialog(cx) {
        ask_before_closing(view.clone(), unsaved, window, cx);
    }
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
            .bruno("Unsaved changes")
            .child(format!("Not saved: {names}"))
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("keep-open")
                            .ghost()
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
        let env_search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search environments..."));
        let subscriptions = vec![
            // The computer changed between light and dark.
            cx.observe_window_appearance(window, |this, window, cx| this.restyle(window, cx)),
            cx.subscribe(&env_search, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&search, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.refresh_rows(cx);
                    cx.notify();
                }
            }),
            // Files may have changed in another program meanwhile.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.reread(cx);
                }
            }),
        ];
        let settings = session.read(cx).settings.clone();
        theme::follow(settings.theme, settings.zoom, window, cx);
        let message = session.read(cx).client_error.clone();
        let mut this = BrussoApp {
            session,
            collection: None,
            collections: Vec::new(),
            collapsed: HashSet::new(),
            rows: Vec::new(),
            search,
            panels: HashMap::new(),
            tabs: Vec::new(),
            active: None,
            sorted: None,
            preview: None,
            environments: None,
            runner: None,
            preferences: None,
            apps: HashMap::new(),
            gits: HashMap::new(),
            mocks: HashMap::new(),
            message,
            search_open: false,
            devtools: devtools::DevTools::default(),
            env_open: false,
            env_global_tab: false,
            env_search,
            drop_at: None,
            copied: None,
            closed: Vec::new(),
            _subscriptions: subscriptions,
        };
        this.restore(folder, cx);
        this
    }

    fn root(&self) -> Option<PathBuf> {
        self.collection.as_ref().map(|c| c.root.clone())
    }

    /// The collection that holds `path`.
    fn root_of(&self, path: &Path) -> Option<PathBuf> {
        self.collections
            .iter()
            .map(|c| &c.root)
            .filter(|root| path.starts_with(root))
            .max_by_key(|root| root.as_os_str().len())
            .cloned()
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
        names.extend(
            self.apps
                .values()
                .map(|app| app.read(cx))
                .filter(|app| app.is_edited(cx))
                .map(AppView::name),
        );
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
        for (path, app) in self.apps.clone() {
            if app.read(cx).is_edited(cx) && !app.update(cx, |app, cx| app.save(cx)) {
                self.active = Some(TabKey::App(path));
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
        if let Some(TabKey::App(path)) = &self.active {
            if let Some(app) = self.apps.get(path) {
                app.update(cx, |app, cx| {
                    app.save(cx);
                });
            }
            return;
        }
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

    /// Brings back the sidebar of last time. The first time, what Bruno has
    /// open is taken over as well.
    fn restore(&mut self, folder: Option<PathBuf>, cx: &mut Context<Self>) {
        let settings = self.session.read(cx).settings.clone();
        let bruno = discover::bruno(&discover::bruno_folders());
        self.session.update(cx, |session, _| {
            session.bruno_default = bruno.default_workspace.clone();
        });
        let mut saved = settings.open.clone();
        // Settings of before the sidebar held more than one collection.
        if saved.is_empty() {
            saved.extend(settings.recent.first().cloned());
        }
        for folder in saved {
            if folder.is_dir() {
                self.add_folder(&folder, cx);
            }
        }
        if !settings.bruno_imported {
            self.add_bruno(bruno.found, cx);
        }
        let last = settings
            .recent
            .first()
            .filter(|root| self.collections.iter().any(|c| &c.root == *root))
            .cloned()
            .or_else(|| self.collections.first().map(|c| c.root.clone()));
        match folder {
            Some(folder) => self.open_collection(folder, cx),
            None => {
                if let Some(root) = last {
                    self.activate(&root, cx);
                    if settings.expanded.is_empty() {
                        self.set_open(root, true, cx);
                    }
                }
            }
        }
        self.refresh_rows(cx);
    }

    fn add_bruno(&mut self, found: discover::Found, cx: &mut Context<Self>) -> usize {
        if found.collections.is_empty() && found.workspaces.is_empty() {
            return 0;
        }
        self.remember_workspaces(&found.workspaces, cx);
        self.session.update(cx, |session, _| {
            session.settings.bruno_imported = true;
            let _ = session.store.save_settings(&session.settings);
        });
        found
            .collections
            .iter()
            .filter(|root| self.add_collection(root, cx).is_ok())
            .count()
    }

    fn import_bruno(&mut self, cx: &mut Context<Self>) {
        let found = discover::bruno(&discover::bruno_folders()).found;
        let count = self.add_bruno(found, cx);
        if self.collection.is_none() {
            if let Some(root) = self.collections.first().map(|c| c.root.clone()) {
                self.activate(&root, cx);
            }
        }
        self.message = Some(match count {
            0 => "Found no collection that Bruno has open.".to_string(),
            n => format!("{n} collections of Bruno are in the sidebar."),
        });
        self.refresh_rows(cx);
        cx.notify();
    }

    fn remember_workspaces(&mut self, workspaces: &[PathBuf], cx: &mut Context<Self>) {
        self.session.update(cx, |session, _| {
            for workspace in workspaces {
                if !session.settings.workspaces.contains(workspace) {
                    session.settings.workspaces.push(workspace.clone());
                }
            }
            let _ = session.store.save_settings(&session.settings);
        });
    }

    /// Adds the collections of `folder` and returns their folders.
    fn add_folder(&mut self, folder: &Path, cx: &mut Context<Self>) -> Vec<PathBuf> {
        let mut found = discover::find(folder);
        self.remember_workspaces(&found.workspaces, cx);
        // A folder of request files with nothing that says what it is.
        let has_requests = std::fs::read_dir(folder).is_ok_and(|entries| {
            entries
                .filter_map(Result::ok)
                .any(|e| e.path().extension().is_some_and(|x| x == "bru"))
        });
        if found.collections.is_empty() && found.workspaces.is_empty() && has_requests {
            found.collections.extend(folder.canonicalize().ok());
        }
        let mut added = Vec::new();
        for root in found.collections {
            match self.add_collection(&root, cx) {
                Ok(()) => added.push(root),
                Err(error) => {
                    self.message = Some(format!("Cannot open {}: {error}", root.display()));
                }
            }
        }
        added
    }

    /// Puts the collection in `root` in the sidebar, or reads it again.
    fn add_collection(&mut self, root: &Path, cx: &mut Context<Self>) -> std::io::Result<()> {
        let collection = Collection::open(root)?;
        if let Some(found) = self
            .collections
            .iter_mut()
            .find(|c| c.root == collection.root)
        {
            *found = collection;
            return Ok(());
        }
        // Folded, as Bruno starts, except for what was left unfolded.
        let expanded = self.session.read(cx).settings.expanded.clone();
        let folders = collection
            .rows(&HashSet::new())
            .into_iter()
            .filter(|row| matches!(row.kind, RowKind::Folder { .. }))
            .map(|row| row.path);
        self.collapsed.extend(
            folders
                .chain([collection.root.clone()])
                .filter(|path| !expanded.contains(path)),
        );
        self.session.update(cx, |session, _| {
            if !session.settings.open.contains(&collection.root) {
                session.settings.open.push(collection.root.clone());
                let _ = session.store.save_settings(&session.settings);
            }
        });
        self.collections.push(collection);
        Ok(())
    }

    /// Makes the collection in `root` the current one. `false` if it may not
    /// be left now.
    fn activate(&mut self, root: &Path, cx: &mut Context<Self>) -> bool {
        if self.root().as_deref() == Some(root) {
            return true;
        }
        let Some(collection) = self.collections.iter().find(|c| c.root == root).cloned() else {
            return false;
        };
        if self
            .environments
            .as_ref()
            .is_some_and(|e| e.read(cx).is_edited())
        {
            self.message = Some(SAVE_ENVIRONMENT_FIRST.to_string());
            cx.notify();
            return false;
        }
        // These belong to the collection they were opened in.
        self.tabs
            .retain(|t| !matches!(t, TabKey::Environments | TabKey::Runner));
        if matches!(self.active, Some(TabKey::Environments | TabKey::Runner)) {
            self.active = None;
        }
        self.environments = None;
        self.runner = None;
        if self.message.as_deref() == Some(SAVE_ENVIRONMENT_FIRST) {
            self.message = None;
        }
        // The tab on screen must be of this collection: a request is sent
        // with the current collection's environment.
        if let Some(TabKey::File(path) | TabKey::App(path)) = &self.active {
            if self.root_of(path).as_deref() != Some(root) {
                self.active = self
                    .tabs
                    .iter()
                    .rev()
                    .find(|tab| {
                        matches!(tab, TabKey::File(p) | TabKey::App(p)
                            if self.root_of(p).as_deref() == Some(root))
                    })
                    .cloned();
            }
        }
        self.session.update(cx, |session, cx| {
            session.activate(&collection);
            session.settings.remember(&collection.root);
            let _ = session.store.save_settings(&session.settings);
            cx.notify();
        });
        self.collection = Some(collection);
        cx.notify();
        true
    }

    /// Opens a folder: a collection, a workspace or a folder that holds
    /// collections.
    fn open_collection(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.message = None;
        let added = self.add_folder(&folder, cx);
        match added.first() {
            Some(first) => {
                // Unfolded, so that what was opened can be seen.
                self.set_open(first.clone(), true, cx);
                self.activate(first, cx);
            }
            None => {
                if self.message.is_none() {
                    self.message = Some(format!("No collection in {}.", folder.display()));
                }
            }
        }
        self.refresh_rows(cx);
        cx.notify();
    }

    /// Takes the collection out of the sidebar. Its files stay.
    fn close_collection(&mut self, root: &Path, cx: &mut Context<Self>) {
        let editing = self.root().as_deref() == Some(root)
            && self
                .environments
                .as_ref()
                .is_some_and(|e| e.read(cx).is_edited());
        if editing || self.edited_under(root, cx) {
            self.message = Some("Save or close the edited tabs first.".to_string());
            cx.notify();
            return;
        }
        let current = self.root().as_deref() == Some(root);
        if current {
            self.environments = None;
            self.runner = None;
            self.tabs
                .retain(|t| !matches!(t, TabKey::Environments | TabKey::Runner));
            self.collection = None;
        }
        self.collections.retain(|c| c.root != root);
        self.mocks.remove(root);
        self.close_under(root, cx);
        self.closed.retain(|(path, _)| !path.starts_with(root));
        self.session.update(cx, |session, _| {
            session.settings.open.retain(|p| p != root);
            session.settings.recent.retain(|p| p != root);
            let _ = session.store.save_settings(&session.settings);
        });
        if current {
            let next = match &self.active {
                Some(TabKey::File(path) | TabKey::App(path)) => self.root_of(path),
                _ => None,
            }
            .or_else(|| self.collections.first().map(|c| c.root.clone()));
            match next {
                Some(next) => {
                    self.activate(&next, cx);
                }
                None => {
                    self.active = None;
                    self.session.update(cx, |session, cx| {
                        session.deactivate();
                        cx.notify();
                    });
                }
            }
        }
        self.refresh_rows(cx);
        cx.notify();
    }

    /// Unfolds or folds a folder or a collection, and remembers it.
    fn set_open(&mut self, path: PathBuf, open: bool, cx: &mut Context<Self>) {
        if open {
            self.collapsed.remove(&path);
        } else {
            self.collapsed.insert(path.clone());
        }
        self.session.update(cx, |session, _| {
            if open {
                session.settings.expanded.insert(path);
            } else {
                session.settings.expanded.remove(&path);
            }
            let _ = session.store.save_settings(&session.settings);
        });
    }

    /// Reads the tree and the environments of the current collection again.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root() else { return };
        match Collection::open(&root) {
            Ok(collection) => {
                self.session.update(cx, |session, _| {
                    let current = session.env_name.clone();
                    session.load_globals();
                    session.choose_environment(&collection.environments, current.as_deref(), false);
                });
                if let Some(found) = self.collections.iter_mut().find(|c| c.root == root) {
                    *found = collection.clone();
                }
                self.collection = Some(collection);
                self.refresh_rows(cx);
            }
            Err(error) => self.message = Some(error.to_string()),
        }
        cx.notify();
    }

    /// Reads every collection again, after work in another program.
    fn reread(&mut self, cx: &mut Context<Self>) {
        for collection in &mut self.collections {
            if let Ok(read) = Collection::open(&collection.root) {
                *collection = read;
            }
        }
        if self.collection.is_some() {
            self.refresh(cx);
        } else {
            self.refresh_rows(cx);
            cx.notify();
        }
    }

    /// A pull or a branch switch rewrote files: reads the tree again, and
    /// every tab without unsaved edits.
    fn files_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh(cx);
        let unedited: Vec<(PathBuf, FileKind)> = self
            .panels
            .values()
            .map(|panel| panel.read(cx))
            .filter(|panel| !panel.is_edited())
            .map(|panel| (panel.path().to_path_buf(), panel.kind()))
            .collect();
        let stale: Vec<TabKey> = self
            .apps
            .iter()
            .filter(|(_, app)| !app.read(cx).is_edited(cx))
            .map(|(path, _)| TabKey::App(path.clone()))
            .collect();
        for tab in stale {
            self.forget_tab(&tab, cx);
        }
        for (path, kind) in unedited {
            // A file that is gone keeps its tab as it was.
            let _ = self.load_panel(path, kind, window, cx);
        }
        if self
            .environments
            .as_ref()
            .is_some_and(|editor| !editor.read(cx).is_edited())
        {
            self.forget_tab(&TabKey::Environments, cx);
            self.environments = None;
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

    /// Asks for a repository and a folder, clones it there and opens what
    /// collections it holds.
    fn clone_repository(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        dialogs::prompt(
            "Clone repository (URL)",
            String::new(),
            "Choose folder…",
            window,
            cx,
            move |address, window, cx| {
                this.update(cx, |_, cx| {
                    let paths = cx.prompt_for_paths(PathPromptOptions {
                        files: false,
                        directories: true,
                        multiple: false,
                        prompt: None,
                    });
                    cx.spawn_in(window, async move |this, cx| {
                        let parent = match paths.await {
                            Ok(Ok(Some(mut paths))) if !paths.is_empty() => paths.remove(0),
                            Ok(Ok(_)) => return,
                            _ => {
                                let _ = this.update(cx, |this, cx| {
                                    this.message =
                                        Some("The folder picker is not available.".to_string());
                                    cx.notify();
                                });
                                return;
                            }
                        };
                        let _ = this.update(cx, |this, cx| {
                            this.message = Some(format!("Cloning {address}…"));
                            cx.notify();
                        });
                        let work = cx.background_executor().spawn(async move {
                            brusso_run::git::Repository::clone_into(&address, &parent)
                        });
                        let cloned = work.await;
                        let _ = this.update(cx, |this, cx| match cloned {
                            Ok(folder) => this.open_collection(folder, cx),
                            Err(error) => {
                                this.message = Some(error);
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                });
            },
        );
    }

    fn import_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        port::import(self.root(), window, cx, move |done, window, cx| {
            this.update(cx, |this, cx| this.ported(done, window, cx));
        });
    }

    fn export_collection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(collection) = &self.collection else {
            return;
        };
        let (root, name) = (collection.root.clone(), collection.name.clone());
        // Unsaved edits are not in the files that are read.
        if !self.unsaved_names(cx).is_empty() {
            self.message = Some("Save the edited tabs before exporting.".to_string());
            cx.notify();
            return;
        }
        let this = cx.entity();
        port::export(root, name, window, cx, move |done, window, cx| {
            this.update(cx, |this, cx| this.ported(done, window, cx));
        });
    }

    fn ported(&mut self, done: port::Done, _: &mut Window, cx: &mut Context<Self>) {
        match done {
            port::Done::Collection(folder, note) => {
                self.open_collection(folder, cx);
                if note.is_some() {
                    self.message = note;
                }
            }
            port::Done::Note(note) => {
                self.refresh(cx);
                self.message = Some(note);
            }
        }
        cx.notify();
    }

    fn select_environment(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let Some(collection) = &self.collection else {
            return;
        };
        let name = index
            .and_then(|i| collection.environments.get(i))
            .map(|e| e.name.clone());
        self.session.update(cx, |session, cx| {
            session.choose_environment(&collection.environments, name.as_deref(), true);
            cx.notify();
        });
        cx.notify();
    }

    fn select_environment_named(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        let index = self.collection.as_ref().and_then(|c| {
            name.as_ref()
                .and_then(|name| c.environments.iter().position(|e| &e.name == name))
        });
        self.select_environment(index, cx);
    }

    fn select_global(&mut self, name: Option<String>, cx: &mut Context<Self>) {
        self.session.update(cx, |session, cx| {
            session.choose_global(name);
            cx.notify();
        });
        cx.notify();
    }

    /// Takes every collection out of the sidebar, keeping those with edits.
    fn close_all_collections(&mut self, cx: &mut Context<Self>) {
        let roots: Vec<PathBuf> = self.collections.iter().map(|c| c.root.clone()).collect();
        for root in roots {
            self.close_collection(&root, cx);
        }
    }

    /// Folds a collection and every folder in it.
    fn collapse_in(&mut self, root: &Path, cx: &mut Context<Self>) {
        let folders: Vec<PathBuf> = self
            .collections
            .iter()
            .filter(|c| c.root == root)
            .flat_map(|c| c.rows(&HashSet::new()))
            .filter(|row| matches!(row.kind, RowKind::Folder { .. }))
            .map(|row| row.path)
            .chain([root.to_path_buf()])
            .collect();
        for folder in folders {
            self.set_open(folder, false, cx);
        }
        self.refresh_rows(cx);
        cx.notify();
    }

    /// The lines of the sidebar: each collection with its tree below it.
    /// A-Z, then Z-A, then the order they were opened in.
    fn sort_collections(&mut self, cx: &mut Context<Self>) {
        self.sorted = match self.sorted {
            None => Some(true),
            Some(true) => Some(false),
            Some(false) => None,
        };
        self.refresh_rows(cx);
        cx.notify();
    }

    fn refresh_rows(&mut self, cx: &App) {
        let query = self.search.read(cx).value().trim().to_lowercase();
        self.rows.clear();
        let mut collections: Vec<&Collection> = self.collections.iter().collect();
        if let Some(ascending) = self.sorted {
            collections.sort_by_key(|c| c.name.to_lowercase());
            if !ascending {
                collections.reverse();
            }
        }
        for collection in collections {
            let open = !query.is_empty() || !self.collapsed.contains(&collection.root);
            let inside: Vec<Row> = if !query.is_empty() {
                // Matching requests with the folders that lead to them.
                let all = collection.rows(&HashSet::new());
                let matches: Vec<PathBuf> = all
                    .iter()
                    .filter(|row| row.name.to_lowercase().contains(&query))
                    .map(|row| row.path.clone())
                    .collect();
                let found: Vec<Row> = all
                    .into_iter()
                    .filter(|row| {
                        matches
                            .iter()
                            .any(|m| m.starts_with(&row.path) || row.path.starts_with(m))
                    })
                    .collect();
                if found.is_empty() {
                    continue;
                }
                found
            } else if open {
                collection.rows(&self.collapsed)
            } else {
                Vec::new()
            };
            self.rows.push(Row {
                depth: 0,
                name: collection.name.clone(),
                path: collection.root.clone(),
                kind: RowKind::Collection { open },
            });
            self.rows.extend(inside.into_iter().map(|mut row| {
                row.depth += 1;
                row
            }));
        }
    }

    /// Opens a request of the tree in Bruno's preview tab.
    fn preview_file(
        &mut self,
        path: PathBuf,
        twice: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opened = self
            .tabs
            .iter()
            .any(|t| matches!(t, TabKey::File(p) | TabKey::App(p) if *p == path));
        self.open_file(path, FileKind::Request, window, cx);
        let Some(tab) = self.active.clone() else {
            return;
        };
        if twice {
            if self.preview.as_ref() == Some(&tab) {
                self.preview = None;
            }
            return;
        }
        if opened {
            return;
        }
        if let Some(last) = self.preview.replace(tab.clone()) {
            let edited = matches!(&last, TabKey::File(p)
                if self.panels.get(p).is_some_and(|p| p.read(cx).is_edited()));
            if last != tab && !edited && self.tabs.contains(&last) {
                // The new tab stands where the old preview was.
                self.tabs.retain(|t| *t != tab);
                if let Some(at) = self.tabs.iter().position(|t| *t == last) {
                    self.close_tab(last, window, cx);
                    let at = at.min(self.tabs.len());
                    self.tabs.insert(at, tab.clone());
                    self.active = Some(tab);
                }
            }
        }
        cx.notify();
    }

    fn click_row(
        &mut self,
        index: usize,
        twice: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.rows.get(index).cloned() else {
            return;
        };
        match row.kind {
            RowKind::Collection { open } | RowKind::Folder { open } => {
                if matches!(row.kind, RowKind::Collection { .. }) {
                    self.activate(&row.path, cx);
                }
                self.set_open(row.path, !open, cx);
                self.refresh_rows(cx);
                cx.notify();
            }
            RowKind::Request { .. } => self.preview_file(row.path, twice, window, cx),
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
        cx.subscribe(&panel, |this, _, _: &VariablesChanged, cx| this.refresh(cx))
            .detach();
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
        if let TabKey::Git(root) = &tab {
            if !self.activate(root, cx) {
                return;
            }
        }
        if let TabKey::File(path) | TabKey::App(path) = &tab {
            if let Some(root) = self.root_of(path) {
                if !self.activate(&root, cx) {
                    return;
                }
            }
        }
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
        if let Some(root) = self.root_of(&path) {
            if !self.activate(&root, cx) {
                return;
            }
        }
        if kind == FileKind::Request
            && brusso_run::apps::read(&path).is_ok_and(|app| app.standalone)
        {
            return self.open_app(path, window, cx);
        }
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

    fn open_app(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !self.apps.contains_key(&path) {
            let source = match brusso_run::apps::read(&path) {
                Ok(source) => source,
                Err(error) => {
                    self.message = Some(format!("{}: {error}", path.display()));
                    return cx.notify();
                }
            };
            let session = self.session.clone();
            let file = path.clone();
            let view = cx.new(|cx| AppView::new(file, source, session, window, cx));
            cx.observe(&view, |_, _, cx| cx.notify()).detach();
            self.apps.insert(path.clone(), view);
        }
        self.message = None;
        self.show(TabKey::App(path), cx);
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

    /// The environments view with the global ones in it.
    fn open_global_environments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_environments(window, cx);
        if let Some(editor) = self.environments.clone() {
            editor.update(cx, |editor, cx| editor.switch(true, window, cx));
        }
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
            let runner = cx.new(|cx| RunView::new(session, window, cx));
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
                if let Some(panel) = self.panels.remove(path) {
                    self.closed.push((path.clone(), panel.read(cx).kind()));
                }
            }
            TabKey::Environments => self.environments = None,
            TabKey::Runner => self.runner = None,
            TabKey::Git(root) => {
                self.gits.remove(root);
            }
            TabKey::Preferences => {
                // A line that was typed in and not left is kept too.
                if let Some(view) = self.preferences.take() {
                    view.update(cx, |view, cx| view.apply(cx));
                }
            }
            TabKey::App(path) => {
                self.apps.remove(path);
            }
        }
        if self.active.as_ref() == Some(tab) {
            self.active = self
                .tabs
                .get(at.min(self.tabs.len().saturating_sub(1)))
                .cloned();
            // The tab that takes its place may be of another collection.
            if let Some(TabKey::File(path) | TabKey::App(path)) = &self.active {
                if let Some(root) = self.root_of(path) {
                    if !self.activate(&root, cx) {
                        self.active = None;
                    }
                }
            }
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
            TabKey::Runner | TabKey::Preferences | TabKey::Git(_) => false,
            TabKey::App(path) => self
                .apps
                .get(path)
                .is_some_and(|a| a.read(cx).is_edited(cx)),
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
            || self
                .apps
                .iter()
                .any(|(file, app)| file.starts_with(path) && app.read(cx).is_edited(cx))
    }

    /// Closes the tabs of files at or under `path`.
    fn close_under(&mut self, path: &Path, cx: &mut Context<Self>) {
        let gone: Vec<TabKey> = self
            .tabs
            .iter()
            .filter(
                |t| matches!(t, TabKey::File(file) | TabKey::App(file) if file.starts_with(path)),
            )
            .cloned()
            .collect();
        for tab in gone {
            self.forget_tab(&tab, cx);
        }
    }

    /// Moves what was dragged in the tree to where it was let go.
    fn move_dragged(
        &mut self,
        dragged: &sidebar::Dragged,
        onto: &Path,
        zone: sidebar::Zone,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root_of(&dragged.path) else {
            return;
        };
        if self.root_of(onto).as_deref() != Some(root.as_path()) {
            self.message = Some("Items can only be moved inside their collection.".to_string());
            cx.notify();
            return;
        }
        // The move renumbers files next to it, which would clash with edits.
        if self.edited_under(&root, cx) {
            self.message = Some("Save or close the edited tabs first.".to_string());
            cx.notify();
            return;
        }
        if !self.activate(&root, cx) {
            return;
        }
        let open: Vec<(PathBuf, FileKind)> = self
            .panels
            .values()
            .map(|panel| panel.read(cx))
            .filter(|panel| panel.path().starts_with(&dragged.path))
            .map(|panel| (panel.path().to_path_buf(), panel.kind()))
            .collect();
        let active = self.active.clone();
        let drop = match zone {
            sidebar::Zone::Into => edit::Drop::Into(onto),
            sidebar::Zone::Before => edit::Drop::Before(onto),
            sidebar::Zone::After => edit::Drop::After(onto),
        };
        let unfolded = dragged.folder && !self.collapsed.contains(&dragged.path);
        match edit::move_item(&root, &dragged.path, drop) {
            Ok(target) => {
                self.close_under(&dragged.path, cx);
                self.report(Ok(()), cx);
                if unfolded {
                    self.set_open(target.clone(), true, cx);
                }
                self.files_changed(window, cx);
                let moved = |path: &Path| match path.strip_prefix(&dragged.path) {
                    Ok(rest) if rest.as_os_str().is_empty() => target.clone(),
                    Ok(rest) => target.join(rest),
                    Err(_) => path.to_path_buf(),
                };
                for (path, kind) in open {
                    self.open_file(moved(&path), kind, window, cx);
                }
                match active {
                    Some(TabKey::File(path)) => self.show(TabKey::File(moved(&path)), cx),
                    Some(tab) => self.show(tab, cx),
                    None => {}
                }
                self.refresh_rows(cx);
            }
            Err(error) => self.report(Err(error), cx),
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
        if command == Command::Close {
            return self.close_collection(&path, cx);
        }
        if let Some(root) = self.root_of(&path) {
            if !self.activate(&root, cx) {
                return;
            }
        }
        let Some(root) = self.root() else { return };
        let this = cx.entity();
        match command {
            Command::NewRequest => self.new_request(path, window, cx),
            Command::NewFolder => {
                dialogs::prompt(
                    "New folder",
                    String::new(),
                    "Create",
                    window,
                    cx,
                    move |name, _, cx| {
                        this.update(cx, |this, cx| {
                            this.collapsed.remove(&path);
                            let created = edit::new_folder(&path, &name).map(|_| ());
                            this.report(created, cx);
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
            Command::Network => network::open(root, window, cx),
            Command::App => self.open_app(path, window, cx),
            Command::Secrets => {
                let session = self.session.clone();
                if let Err(error) = secret_manager::open(root, session, window, cx) {
                    self.message = Some(error);
                    cx.notify();
                }
            }
            Command::NewApp => {
                dialogs::prompt(
                    "New app",
                    String::new(),
                    "Create",
                    window,
                    cx,
                    move |name, window, cx| {
                        this.update(cx, |this, cx| {
                            this.collapsed.remove(&path);
                            match edit::new_app(&path, &name) {
                                Ok(file) => {
                                    this.report(Ok(()), cx);
                                    this.open_app(file, window, cx);
                                }
                                Err(error) => this.report(Err(error), cx),
                            }
                        })
                    },
                );
            }
            Command::Docs => docs::open(root, window, cx),
            Command::Mock => {
                let view = self
                    .mocks
                    .entry(root.clone())
                    .or_insert_with(|| cx.new(|cx| mock::MockView::new(root, window, cx)))
                    .clone();
                mock::open(view, window, cx)
            }
            Command::Git => self.open_git(root, window, cx),
            Command::Close => {}
            Command::Reveal => cx.reveal_path(&path),
            Command::Terminal => self.open_terminal_at(path, window, cx),
            Command::Copy => self.copied = Some(path),
            Command::Paste => {
                let folder = if path.is_dir() {
                    path
                } else {
                    path.parent().map(Path::to_path_buf).unwrap_or(root)
                };
                let Some(source) = self.copied.clone() else {
                    self.message = Some("Copy a request or a folder first.".to_string());
                    cx.notify();
                    return;
                };
                self.collapsed.remove(&folder);
                let pasted = edit::copy_into(&source, &folder).map(|_| ());
                self.report(pasted, cx);
            }
            Command::Code | Command::Examples => {
                self.open_file(path, FileKind::Request, window, cx);
                if let Some(panel) = self.active_panel() {
                    panel.update(cx, |panel, cx| {
                        if command == Command::Code {
                            panel.show_code(window, cx)
                        } else {
                            panel.show_examples(window, cx)
                        }
                    });
                }
            }
            Command::Collapse => self.collapse_in(&path, cx),
            Command::Export => self.export_collection(window, cx),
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
            Command::Duplicate => match path
                .parent()
                .ok_or_else(|| std::io::Error::other("nothing to copy"))
                .and_then(|parent| edit::copy_into(&path, parent))
            {
                Ok(copy) => {
                    self.report(Ok(()), cx);
                    if copy.is_file() {
                        self.open_file(copy, FileKind::Request, window, cx);
                    }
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

    fn new_request(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.new_request_as(folder, 0, window, cx)
    }

    fn new_request_as(
        &mut self,
        folder: PathBuf,
        kind: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        new_request::open(
            folder.clone(),
            kind,
            window,
            cx,
            move |file, note, window, cx| {
                this.update(cx, |this, cx| {
                    this.set_open(folder.clone(), true, cx);
                    this.report(Ok(()), cx);
                    this.open_file(file, FileKind::Request, window, cx);
                    if note.is_some() {
                        this.message = note;
                        cx.notify();
                    }
                })
            },
        );
    }

    /// Swaps the open tab with its neighbour.
    fn move_tab(&mut self, by: isize, cx: &mut Context<Self>) {
        let at = self
            .active
            .as_ref()
            .and_then(|active| self.tabs.iter().position(|t| t == active));
        if let Some(at) = at {
            if let Some(to) = at.checked_add_signed(by).filter(|to| *to < self.tabs.len()) {
                self.tabs.swap(at, to);
                cx.notify();
            }
        }
    }

    fn about(&mut self, cx: &mut Context<Self>) {
        self.message = Some(concat!("Brusso ", env!("CARGO_PKG_VERSION")).into());
        cx.notify();
    }

    fn step_tab(&mut self, by: usize, cx: &mut Context<Self>) {
        let at = self
            .active
            .as_ref()
            .and_then(|active| self.tabs.iter().position(|t| t == active));
        if let Some(at) = at {
            let next = self.tabs[(at + by) % self.tabs.len()].clone();
            self.show(next, cx);
        }
    }

    fn change_settings(
        &mut self,
        change: impl FnOnce(&mut brusso_run::config::Settings),
        cx: &mut Context<Self>,
    ) {
        self.session.update(cx, |session, _| {
            change(&mut session.settings);
            let _ = session.store.save_settings(&session.settings);
        });
        cx.notify();
        // The panels read the layout from the settings.
        for panel in self.panels.values() {
            panel.update(cx, |_, cx| cx.notify());
        }
    }

    fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.change_settings(|s| s.sidebar_hidden = !s.sidebar_hidden, cx);
    }

    fn toggle_orientation(&mut self, cx: &mut Context<Self>) {
        self.change_settings(|s| s.vertical = !s.vertical, cx);
    }

    fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_open = !self.search_open;
        if self.search_open {
            if self.session.read(cx).settings.sidebar_hidden {
                self.toggle_sidebar(cx);
            }
            self.search
                .update(cx, |search, cx| search.focus(window, cx));
        } else {
            // A hidden filter must not keep hiding requests.
            self.search
                .update(cx, |search, cx| search.set_value("", window, cx));
            self.refresh_rows(cx);
        }
        cx.notify();
    }

    /// What a pick in the search or history window does.
    fn opener(&self, cx: &mut Context<Self>) -> tools::Open {
        let view = cx.entity();
        std::rc::Rc::new(move |collection, path, window, cx| {
            view.update(cx, |this, cx| {
                if !this.collections.iter().any(|c| c.root == collection) {
                    this.open_collection(collection, cx);
                }
                if path.is_file() {
                    this.open_file(path, FileKind::Request, window, cx);
                } else {
                    this.message = Some(format!("{} is gone.", path.display()));
                    cx.notify();
                }
            })
        })
    }

    fn open_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.opener(cx);
        if self.collections.is_empty() {
            self.message = Some("Open a collection first.".to_string());
            cx.notify();
        } else {
            tools::search(&self.collections, open, window, cx);
        }
    }

    fn open_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.opener(cx);
        tools::history(self.session.clone(), open, window, cx);
    }

    fn open_cookies(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        tools::cookies(self.session.clone(), window, cx);
    }

    /// Bruno's Git UI tab of the collection at `root`.
    fn open_git(&mut self, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !self.activate(&root, cx) {
            return;
        }
        let view = match self.gits.get(&root) {
            Some(view) => view.clone(),
            None => {
                let app = cx.entity();
                let changed: git::Changed = std::rc::Rc::new(move |window, cx| {
                    app.update(cx, |this, cx| this.files_changed(window, cx))
                });
                let name = self
                    .collection
                    .as_ref()
                    .map(|c| c.name.clone())
                    .unwrap_or_default();
                let path = root.clone();
                let view = cx.new(|cx| git::GitView::new(path, name, changed, window, cx));
                cx.observe(&view, |_, _, cx| cx.notify()).detach();
                let folder = root.clone();
                cx.subscribe_in(
                    &view,
                    window,
                    move |this, _, _: &git::OpenTerminal, window, cx| {
                        this.open_terminal_at(folder.clone(), window, cx)
                    },
                )
                .detach();
                self.gits.insert(root.clone(), view.clone());
                view
            }
        };
        view.update(cx, |view, cx| view.refresh(window, cx));
        self.show(TabKey::Git(root), cx);
    }

    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preferences.is_none() {
            let session = self.session.clone();
            let view = cx.new(|cx| settings::Preferences::new(session, window, cx));
            cx.observe(&view, |_, _, cx| cx.notify()).detach();
            cx.subscribe_in(
                &view,
                window,
                |this, _, _: &settings::Restyle, window, cx| {
                    this.restyle(window, cx);
                    cx.refresh_windows();
                },
            )
            .detach();
            self.preferences = Some(view);
        }
        self.show(TabKey::Preferences, cx);
    }

    fn set_theme(&mut self, choice: ThemeChoice, window: &mut Window, cx: &mut Context<Self>) {
        self.session.update(cx, |session, _| {
            session.settings.theme = choice;
            let _ = session.store.save_settings(&session.settings);
        });
        self.restyle(window, cx);
    }

    /// Draws again in the chosen theme and size.
    fn restyle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = &self.session.read(cx).settings;
        let (choice, zoom) = (settings.theme, settings.zoom);
        theme::follow(choice, zoom, window, cx);
        cx.notify();
    }

    fn zoom(&mut self, steps: i32, window: &mut Window, cx: &mut Context<Self>) {
        self.session.update(cx, |session, _| {
            session.settings.zoom = if steps == 0 {
                brusso_run::config::Settings::default().zoom
            } else {
                session.settings.zoomed(steps)
            };
            let _ = session.store.save_settings(&session.settings);
        });
        self.restyle(window, cx);
        cx.refresh_windows();
    }
}
