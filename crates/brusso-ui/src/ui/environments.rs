//! The environment editor. Secret values are kept in Brusso's own settings
//! folder, never in the collection.

use crate::ui::bruno;
use brusso_bru::KeyValue;
use brusso_run::{
    collection::Collection,
    config::{GlobalEnvironment, GlobalVariable},
    edit,
};
use gpui::{
    div, prelude::FluentBuilder as _, AppContext as _, Context, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    menu::DropdownMenu as _,
    v_flex, ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _,
};
use gpui_kit_assets::IconName;

use super::{
    dialogs, icons,
    rows::{RowsChanged, RowsEditor},
    session::Session,
    theme::{self, r},
};

/// Environments were written or removed.
pub struct Saved;

pub struct EnvEditor {
    session: Entity<Session>,
    names: Vec<String>,
    selected: Option<String>,
    /// Editing the global environments instead of the collection's.
    global: bool,
    /// The selected global environment is a file of the workspace.
    shared: bool,
    /// The environment the selected one inherits from.
    parent: Option<String>,
    variables: Entity<RowsEditor>,
    secrets: Entity<RowsEditor>,
    edited: bool,
    error: Option<String>,
    /// Filters the list of environments.
    search: Entity<InputState>,
    /// The Secrets tab is open, not Variables.
    secret_tab: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Saved> for EnvEditor {}

impl EnvEditor {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let variables = cx.new(|cx| RowsEditor::new("env-vars", false, &[], window, cx));
        let secrets = cx.new(|cx| RowsEditor::new("env-secrets", false, &[], window, cx));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search environments..."));
        let mut subscriptions: Vec<Subscription> = [&variables, &secrets]
            .map(|editor| {
                cx.subscribe(editor, |this, _, _: &RowsChanged, cx| {
                    this.edited = true;
                    cx.notify();
                })
            })
            .into();
        subscriptions.push(cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        }));
        let current = session.read(cx).env_name.clone();
        let mut this = EnvEditor {
            session,
            names: Vec::new(),
            selected: None,
            global: false,
            shared: false,
            parent: None,
            variables,
            secrets,
            edited: false,
            error: None,
            search,
            secret_tab: false,
            _subscriptions: subscriptions,
        };
        this.load(current, window, cx);
        this
    }

    pub fn is_edited(&self) -> bool {
        self.edited
    }

    /// Reads the environments again and shows `name`, or the first one.
    pub fn load(&mut self, name: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        let (variables, secrets) = if self.global {
            self.names = session.globals.iter().map(|g| g.name.clone()).collect();
            let found = session
                .globals
                .iter()
                .find(|g| Some(&g.name) == name.as_ref())
                .or_else(|| session.globals.first());
            self.selected = found.map(|g| g.name.clone());
            self.parent = None;
            let row = |v: &GlobalVariable| KeyValue {
                name: v.name.clone(),
                value: v.value.clone(),
                enabled: v.enabled,
                description: String::new(),
            };
            self.shared = found.is_some_and(|g| g.file.is_some());
            (
                found
                    .into_iter()
                    .flat_map(|g| &g.variables)
                    .map(row)
                    .collect(),
                found
                    .into_iter()
                    .flat_map(|g| &g.secrets)
                    .map(row)
                    .collect(),
            )
        } else {
            let environments = session
                .root
                .as_ref()
                .and_then(|root| Collection::open(root).ok())
                .map(|c| c.environments)
                .unwrap_or_default();
            self.names = environments.iter().map(|e| e.name.clone()).collect();
            let found = environments
                .iter()
                .find(|e| Some(&e.name) == name.as_ref())
                .or_else(|| environments.first());
            self.selected = found.map(|e| e.name.clone());
            self.parent = found.and_then(|e| e.extends.clone());
            let (variables, mut secrets) = found
                .map(|e| {
                    (
                        e.environment.variables.clone(),
                        e.environment.secrets.clone(),
                    )
                })
                .unwrap_or_default();
            if let Some(name) = &self.selected {
                let values = session.secret_values(name);
                for secret in &mut secrets {
                    if let Some((_, value)) = values.iter().find(|(n, _)| *n == secret.name) {
                        secret.value = value.clone();
                    }
                }
            }
            (variables, secrets)
        };
        self.variables
            .update(cx, |e, cx| e.set(&variables, window, cx));
        self.secrets.update(cx, |e, cx| e.set(&secrets, window, cx));
        self.edited = false;
        self.error = None;
        cx.notify();
    }

    /// Writes the global environments, and tells the rest of the application.
    fn store_globals(&mut self, cx: &mut Context<Self>) -> bool {
        let stored = self.session.update(cx, |session, cx| {
            cx.notify();
            let own: Vec<GlobalEnvironment> = session
                .globals
                .iter()
                .filter(|g| g.file.is_none())
                .cloned()
                .collect();
            let stored = session.store.save_globals(&own);
            session.load_globals();
            stored
        });
        self.error = stored.err().map(|e| format!("Not saved: {e}"));
        cx.emit(Saved);
        cx.notify();
        self.error.is_none()
    }

    /// The workspace and file of a global environment that has one.
    fn global_file(&self, name: &str, cx: &Context<Self>) -> Option<(std::path::PathBuf, String)> {
        let session = self.session.read(cx);
        session
            .globals
            .iter()
            .find(|g| g.name == name)?
            .file
            .clone()
    }

    /// Writes the variables and secret names to the environment's file, and
    /// the secret values to Brusso's settings folder.
    fn save_file(
        &mut self,
        root: std::path::PathBuf,
        name: String,
        cx: &mut Context<Self>,
    ) -> bool {
        let variables = self.variables.read(cx).values(cx);
        let secrets = self.secrets.read(cx).values(cx);
        let parent = (!self.global).then(|| self.parent.clone());
        let written =
            edit::save_environment(&root, &name, &variables, &secrets).and_then(
                |()| match &parent {
                    Some(parent) => edit::set_environment_parent(&root, &name, parent.as_deref()),
                    None => Ok(()),
                },
            );
        if let Err(error) = written {
            self.error = Some(format!("Not saved: {error}"));
            cx.notify();
            return false;
        }
        let values = secrets
            .iter()
            .filter(|s| !s.name.is_empty() && !s.value.is_empty())
            .map(|s: &KeyValue| (s.name.clone(), s.value.clone()))
            .collect();
        let stored = self.session.update(cx, |session, cx| {
            session
                .secrets
                .entry(root)
                .or_default()
                .insert(name, values);
            let stored = session.store.save_secrets(&session.secrets);
            session.load_globals();
            cx.notify();
            stored
        });
        self.error = stored
            .err()
            .map(|e| format!("Secret values not saved: {e}"));
        self.edited = false;
        cx.emit(Saved);
        cx.notify();
        true
    }

    fn save_global(&mut self, name: &str, cx: &mut Context<Self>) -> bool {
        if let Some((root, file)) = self.global_file(name, cx) {
            return self.save_file(root, file, cx);
        }
        let variables: Vec<GlobalVariable> = self
            .variables
            .read(cx)
            .values(cx)
            .into_iter()
            .filter(|v| !v.name.is_empty())
            .map(|v| GlobalVariable {
                name: v.name,
                value: v.value,
                enabled: v.enabled,
            })
            .collect();
        self.session.update(cx, |session, _| {
            if let Some(found) = session.globals.iter_mut().find(|g| g.name == name) {
                found.variables = variables;
            }
        });
        let saved = self.store_globals(cx);
        self.edited = !saved;
        saved
    }

    pub fn save(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(name) = self.selected.clone() else {
            return true;
        };
        if self.global {
            return self.save_global(&name, cx);
        }
        match self.session.read(cx).root.clone() {
            Some(root) => self.save_file(root, name, cx),
            None => true,
        }
    }

    fn create(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.global {
            if self.names.contains(&name) {
                self.error = Some("this environment already exists".to_string());
                cx.notify();
                return;
            }
            self.session.update(cx, |session, _| {
                session.globals.push(GlobalEnvironment {
                    name: name.clone(),
                    variables: Vec::new(),
                    file: None,
                    secrets: Vec::new(),
                });
            });
            self.store_globals(cx);
            self.load(Some(name), window, cx);
            return;
        }
        let Some(root) = self.session.read(cx).root.clone() else {
            return;
        };
        let result = edit::environment_file(&root, &name).and_then(|file| {
            if file.exists() {
                return Err(std::io::Error::other("this environment already exists"));
            }
            edit::save_environment(&root, &name, &[], &[])
        });
        match result {
            Ok(()) => {
                let name = edit::file_name(&name).unwrap_or(name);
                self.load(Some(name), window, cx);
                cx.emit(Saved);
            }
            Err(error) => {
                self.error = Some(error.to_string());
                cx.notify();
            }
        }
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.global {
            let name = self.selected.clone().unwrap_or_default();
            if let Some((root, file)) = self.global_file(&name, cx) {
                return self.delete_file(root, file, window, cx);
            }
            self.session.update(cx, |session, _| {
                session.globals.retain(|g| g.name != name);
                if session.settings.global_environment.as_ref() == Some(&name) {
                    session.choose_global(None);
                }
            });
            self.store_globals(cx);
            self.load(None, window, cx);
            return;
        }
        let (Some(name), Some(root)) = (self.selected.clone(), self.session.read(cx).root.clone())
        else {
            return;
        };
        self.delete_file(root, name, window, cx);
    }

    fn delete_file(
        &mut self,
        root: std::path::PathBuf,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let removed = edit::environment_file(&root, &name).and_then(std::fs::remove_file);
        match removed {
            Ok(()) => {
                self.session.update(cx, |session, _| {
                    if let Some(values) = session.secrets.get_mut(&root) {
                        values.remove(&name);
                        let _ = session.store.save_secrets(&session.secrets);
                    }
                    session.load_globals();
                });
                self.load(None, window, cx);
                cx.emit(Saved);
            }
            Err(error) => {
                self.error = Some(error.to_string());
                cx.notify();
            }
        }
    }

    /// Gives the selected environment another name, or copies it.
    fn rename(&mut self, new: String, copy: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.selected.clone() else {
            return;
        };
        // The new file takes what is on screen, not what was last written.
        if self.edited && !self.save(cx) {
            return;
        }
        let file = if self.global {
            self.global_file(&name, cx)
        } else {
            self.session
                .read(cx)
                .root
                .clone()
                .map(|root| (root, name.clone()))
        };
        let result = match file {
            Some((root, file)) => {
                let made = if copy {
                    edit::duplicate_environment(&root, &file)
                } else {
                    edit::rename_environment(&root, &file, &new)
                };
                made.map_err(|e| e.to_string()).inspect(|made| {
                    // Secret values are stored under the environment's name.
                    self.session.update(cx, |session, _| {
                        if let Some(values) = session.secrets.get_mut(&root) {
                            let stored = if copy {
                                values.get(&name).cloned()
                            } else {
                                values.remove(&name)
                            };
                            if let Some(stored) = stored {
                                values.insert(made.clone(), stored);
                                let _ = session.store.save_secrets(&session.secrets);
                            }
                        }
                        if !copy && session.env_name.as_ref() == Some(&name) {
                            session.env_name = Some(made.clone());
                        }
                        // The choice remembered for the collection follows.
                        let chosen = session.settings.environments.get_mut(&root);
                        if let Some(chosen) = chosen.filter(|c| !copy && **c == name) {
                            *chosen = made.clone();
                            let _ = session.store.save_settings(&session.settings);
                        }
                        session.load_globals();
                    });
                })
            }
            None => {
                let made = if copy {
                    (1..)
                        .map(|n| match n {
                            1 => format!("{name} copy"),
                            n => format!("{name} copy {n}"),
                        })
                        .find(|made| !self.names.contains(made))
                        .unwrap_or_default()
                } else {
                    new.trim().to_string()
                };
                if made != name && self.names.contains(&made) {
                    Err("this environment already exists".to_string())
                } else {
                    self.session.update(cx, |session, _| {
                        let found = session.globals.iter().position(|g| g.name == name);
                        if let Some(at) = found {
                            if copy {
                                let mut new = session.globals[at].clone();
                                new.name = made.clone();
                                session.globals.push(new);
                            } else {
                                session.globals[at].name = made.clone();
                                if session.settings.global_environment.as_ref() == Some(&name) {
                                    session.choose_global(Some(made.clone()));
                                }
                            }
                        }
                    });
                    self.store_globals(cx);
                    Ok(made)
                }
            }
        };
        match result {
            Ok(made) => {
                self.load(Some(made), window, cx);
                cx.emit(Saved);
            }
            Err(error) => {
                self.error = Some(error);
                cx.notify();
            }
        }
    }

    pub(super) fn switch(&mut self, global: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.global != global && (!self.edited || self.save(cx)) {
            self.global = global;
            let current = if global {
                self.session.read(cx).global().map(|g| g.name.clone())
            } else {
                self.session.read(cx).env_name.clone()
            };
            self.load(current, window, cx);
        }
    }

    /// The "Inherits from" menu of a collection environment.
    fn parent_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let current = self.parent.clone();
        let choices: Vec<String> = self
            .names
            .iter()
            .filter(|n| Some(*n) != self.selected.as_ref())
            .cloned()
            .collect();
        let label = current.clone().unwrap_or_else(|| "nothing".to_string());
        Button::new("environment-parent")
            .ghost()
            .xsmall()
            .dropdown_caret(true)
            .label(format!("Inherits from {label}"))
            .dropdown_menu(move |mut menu, _, _| {
                for choice in std::iter::once(None).chain(choices.iter().cloned().map(Some)) {
                    let this = this.clone();
                    let checked = current == choice;
                    menu = menu.item(
                        bruno::choice(choice.clone().unwrap_or_else(|| "Nothing".into()), checked)
                            .on_click(move |_, _, cx| {
                                let choice = choice.clone();
                                this.update(cx, |this, cx| {
                                    this.parent = choice;
                                    this.edited = true;
                                    cx.notify();
                                })
                            }),
                    );
                }
                menu
            })
    }

    fn select(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        // Edits are written before another environment takes their place.
        if !self.edited || self.save(cx) {
            self.load(Some(name), window, cx);
        }
    }
}

impl EnvEditor {
    fn ask_new(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity();
        dialogs::prompt(
            "New environment",
            String::new(),
            "Create",
            window,
            cx,
            move |name, window, cx| this.update(cx, |this, cx| this.create(name, window, cx)),
        );
    }

    /// The column of environments, with its search.
    fn list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme::colors(cx.theme().is_dark());
        let hover = theme::hex(colors.row_hover);
        let green = theme::status_color(200, cx.theme().is_dark());
        let session = self.session.read(cx);
        let active = if self.global {
            session.global().map(|g| g.name.clone())
        } else {
            session.env_name.clone()
        };
        let filter = self.search.read(cx).value().trim().to_lowercase();

        let header = h_flex()
            .h(r(28.))
            .px(r(6.))
            .gap(r(4.))
            .items_center()
            .child(
                div()
                    .flex_1()
                    .text_size(r(theme::SMALL))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Environments"),
            )
            .child(
                bruno::icon_button("new-environment", IconName::Plus)
                    .xsmall()
                    .tooltip("Create environment")
                    .on_click(cx.listener(|this, _, window, cx| this.ask_new(window, cx))),
            );
        let scope =
            h_flex()
                .px(r(4.))
                .gap(r(4.))
                .children(
                    [(false, "Collection"), (true, "Global")].map(|(global, label)| {
                        Button::new(label)
                            .ghost()
                            .xsmall()
                            .selected(self.global == global)
                            .label(label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.switch(global, window, cx)
                            }))
                    }),
                );
        let rows =
            self.names
                .iter()
                .enumerate()
                .filter(|(_, name)| name.to_lowercase().contains(&filter))
                .map(|(index, name)| {
                    let chosen = self.selected.as_ref() == Some(name);
                    let name = name.clone();
                    h_flex()
                        .id(("environment", index))
                        .h(r(25.6))
                        .px(r(8.))
                        .gap(r(8.))
                        .items_center()
                        .rounded(r(6.))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .when(chosen, |this| this.bg(hover))
                        .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                        .when(active.as_ref() == Some(&name), |this| {
                            this.child(icons::icon("check").size(r(16.)).text_color(green))
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.select(name.clone(), window, cx)
                        }))
                })
                .collect::<Vec<_>>();

        v_flex()
            .w(r(240.))
            .flex_shrink_0()
            .h_full()
            .p(r(8.))
            .gap(r(6.))
            .border_r_1()
            .border_color(theme::hex(colors.table_border))
            .child(header)
            .child(scope)
            .child(
                div().px(r(4.)).child(
                    Input::new(&self.search)
                        .small()
                        .prefix(icons::icon("search").size(r(13.)))
                        .cleanable(true),
                ),
            )
            .child(
                v_flex()
                    .id("environment-list")
                    .flex_1()
                    .min_h_0()
                    .px(r(4.))
                    .gap(r(1.))
                    .overflow_y_scroll()
                    .children(rows),
            )
    }

    /// The name of the open environment with what can be done with it.
    fn heading(&self, name: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme::colors(cx.theme().is_dark());
        let icon = theme::hex(colors.icon);
        let action = |id: &'static str, glyph: &'static str, tooltip: &'static str| {
            Button::new(id)
                .ghost()
                .small()
                .icon(icons::icon(glyph))
                .text_color(icon)
                .tooltip(tooltip)
        };
        h_flex()
            .px(r(20.))
            .py(r(8.))
            .gap(r(2.))
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(name.to_string()),
            )
            .children((!self.global).then(|| self.parent_menu(cx)))
            .child(
                action("rename-environment", "edit", "Rename").on_click(cx.listener(
                    |this, _, window, cx| {
                        let view = cx.entity();
                        let name = this.selected.clone().unwrap_or_default();
                        dialogs::prompt(
                            "Rename environment",
                            name,
                            "Rename",
                            window,
                            cx,
                            move |new, window, cx| {
                                view.update(cx, |view, cx| view.rename(new, false, window, cx))
                            },
                        );
                    },
                )),
            )
            .child(action("copy-environment", "copy", "Copy").on_click(
                cx.listener(|this, _, window, cx| this.rename(String::new(), true, window, cx)),
            ))
            .child(
                action("delete-environment", "trash", "Delete").on_click(cx.listener(
                    |this, _, window, cx| {
                        let view = cx.entity();
                        let name = this.selected.clone().unwrap_or_default();
                        dialogs::confirm(
                            "Delete environment",
                            format!("Delete `{name}`?"),
                            "Delete",
                            window,
                            cx,
                            move |window, cx| view.update(cx, |view, cx| view.delete(window, cx)),
                        );
                    },
                )),
            )
    }

    /// The Variables and Secrets tabs with their table, and Save below.
    fn details(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let secrets = !self.global || self.shared;
        let secret_tab = secrets && self.secret_tab;
        let count = |editor: &Entity<RowsEditor>, cx: &Context<Self>| {
            let filled = editor.read(cx).values(cx).len();
            (filled > 0).then(|| bruno::Mark::Count(filled.to_string().into()))
        };
        let mut tabs = vec![bruno::Tab {
            label: "Variables".into(),
            mark: count(&self.variables, cx),
        }];
        if secrets {
            tabs.push(bruno::Tab {
                label: "Secrets".into(),
                mark: count(&self.secrets, cx),
            });
        }
        let view = cx.entity();
        let tabs = bruno::tabs(
            "environment-tabs",
            tabs,
            usize::from(secret_tab),
            window,
            cx,
            move |index, _, cx| {
                view.update(cx, |this, cx| {
                    this.secret_tab = index == 1;
                    cx.notify();
                })
            },
        );
        let note = if secret_tab {
            Some("Secret values stay on this computer, unencrypted, outside the collection.")
        } else if self.global && !self.shared {
            Some(
                "Global variables are seen by every collection and stay on this computer, \
                 unencrypted.",
            )
        } else {
            None
        };

        v_flex()
            .flex_1()
            .min_h_0()
            .px(r(20.))
            .gap(r(8.))
            .child(tabs)
            .child(
                v_flex()
                    .id("environment-editor")
                    .flex_1()
                    .min_h_0()
                    .pt(r(4.))
                    .gap(r(8.))
                    .overflow_y_scroll()
                    .child(if secret_tab {
                        self.secrets.clone()
                    } else {
                        self.variables.clone()
                    })
                    .children(note.map(|note| div().text_color(muted).child(note))),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .py(r(12.))
                    .gap(r(8.))
                    .child(
                        bruno::button("save-environment")
                            .primary()
                            .label("Save")
                            .disabled(!self.edited)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save(cx);
                            })),
                    )
                    .child(
                        bruno::button("reset-environment")
                            .ghost()
                            .label("Reset")
                            .disabled(!self.edited)
                            .on_click(cx.listener(|this, _, window, cx| {
                                let name = this.selected.clone();
                                this.load(name, window, cx)
                            })),
                    ),
            )
    }
}

impl Render for EnvEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let red = theme::status_color(500, cx.theme().is_dark());
        let list = self.list(cx);
        let page = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .children(self.error.clone().map(|e| {
                div()
                    .px(r(20.))
                    .text_color(red)
                    .child(SharedString::from(e))
            }))
            .map(|this| match self.selected.clone() {
                None => this.child(
                    div()
                        .px(r(20.))
                        .py(r(12.))
                        .text_color(muted)
                        .child("No environment yet."),
                ),
                Some(name) => {
                    let heading = self.heading(&name, cx);
                    this.child(heading).child(self.details(window, cx))
                }
            });

        h_flex().size_full().items_start().child(list).child(page)
    }
}
