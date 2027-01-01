//! The environment editor. Secret values are kept in Brusso's own settings
//! folder, never in the collection.

use brusso_bru::KeyValue;
use brusso_run::{
    collection::Collection,
    config::{GlobalEnvironment, GlobalVariable},
    edit,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, AppContext as _, Context, Entity, EventEmitter,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex, ActiveTheme as _, Disableable as _, IconName, Selectable as _, Sizable as _,
};

use super::{
    dialogs,
    rows::{RowsChanged, RowsEditor},
    session::Session,
    theme,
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
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Saved> for EnvEditor {}

impl EnvEditor {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let variables = cx.new(|cx| RowsEditor::new("env-vars", false, &[], window, cx));
        let secrets = cx.new(|cx| RowsEditor::new("env-secrets", false, &[], window, cx));
        let subscriptions = [&variables, &secrets]
            .map(|editor| {
                cx.subscribe(editor, |this, _, _: &RowsChanged, cx| {
                    this.edited = true;
                    cx.notify();
                })
            })
            .into();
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

    fn switch(&mut self, global: bool, window: &mut Window, cx: &mut Context<Self>) {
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
                        PopupMenuItem::new(choice.clone().unwrap_or_else(|| "Nothing".into()))
                            .checked(checked)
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

impl Render for EnvEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let red = theme::status_color(500, cx.theme().is_dark());

        let list =
            v_flex()
                .w(px(200.))
                .flex_shrink_0()
                .h_full()
                .p_2()
                .gap_1()
                .border_r_1()
                .border_color(border)
                .child(h_flex().gap_1().pb_1().children(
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
                ))
                .children(self.names.iter().enumerate().map(|(index, name)| {
                    let name = name.clone();
                    Button::new(("environment", index))
                        .ghost()
                        .small()
                        .selected(self.selected.as_ref() == Some(&name))
                        .label(name.clone())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.select(name.clone(), window, cx)
                        }))
                }))
                .child(
                    Button::new("new-environment")
                        .outline()
                        .small()
                        .icon(IconName::Plus)
                        .label("New environment")
                        .on_click(cx.listener(|_, _, window, cx| {
                            let this = cx.entity();
                            dialogs::prompt(
                                "New environment",
                                String::new(),
                                "Create",
                                window,
                                cx,
                                move |name, window, cx| {
                                    this.update(cx, |this, cx| this.create(name, window, cx))
                                },
                            );
                        })),
                );

        let editor = v_flex()
            .id("environment-editor")
            .flex_1()
            .min_w_0()
            .h_full()
            .p_3()
            .gap_2()
            .overflow_y_scroll()
            .children(
                self.error
                    .clone()
                    .map(|e| div().text_color(red).child(SharedString::from(e))),
            )
            .map(|this| match &self.selected {
                None => this.child(div().text_color(muted).child("No environment yet.")),
                Some(name) => this
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(name.clone())
                            .when(self.edited, |this| {
                                this.child(div().text_color(muted).child("• not saved"))
                            })
                            .child(
                                Button::new("save-environment")
                                    .primary()
                                    .xsmall()
                                    .label("Save")
                                    .disabled(!self.edited)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save(cx);
                                    })),
                            )
                            .child(
                                Button::new("delete-environment")
                                    .outline()
                                    .xsmall()
                                    .label("Delete")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let view = cx.entity();
                                        let name = this.selected.clone().unwrap_or_default();
                                        dialogs::confirm(
                                            "Delete environment",
                                            format!("Delete `{name}` and its file?"),
                                            "Delete",
                                            window,
                                            cx,
                                            move |window, cx| {
                                                view.update(cx, |view, cx| view.delete(window, cx))
                                            },
                                        );
                                    })),
                            ),
                    )
                    .when(!self.global, |this| this.child(self.parent_menu(cx)))
                    .child(div().pt_2().text_color(muted).child("Variables"))
                    .child(self.variables.clone())
                    .when(!self.global || self.shared, |this| {
                        this.child(div().pt_3().text_color(muted).child(
                            "Secrets (values stay on this computer, unencrypted, \
                             outside the collection)",
                        ))
                        .child(self.secrets.clone())
                    })
                    .when(self.global && !self.shared, |this| {
                        this.child(div().pt_3().text_color(muted).child(
                            "Global variables are seen by every collection and stay on \
                             this computer, unencrypted.",
                        ))
                    }),
            });

        h_flex().size_full().items_start().child(list).child(editor)
    }
}
