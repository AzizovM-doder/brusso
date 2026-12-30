//! The environment editor. Secret values are kept in Brusso's own settings
//! folder, never in the collection.

use brusso_bru::KeyValue;
use brusso_run::{collection::Collection, edit};
use gpui::{
    div, prelude::FluentBuilder as _, px, AppContext as _, Context, Entity, EventEmitter,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex, v_flex, ActiveTheme as _, Disableable as _, IconName, Selectable as _, Sizable as _,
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
        self.variables
            .update(cx, |e, cx| e.set(&variables, window, cx));
        self.secrets.update(cx, |e, cx| e.set(&secrets, window, cx));
        self.edited = false;
        self.error = None;
        cx.notify();
    }

    pub fn save(&mut self, cx: &mut Context<Self>) -> bool {
        let (Some(name), Some(root)) = (self.selected.clone(), self.session.read(cx).root.clone())
        else {
            return true;
        };
        let variables = self.variables.read(cx).values(cx);
        let secrets = self.secrets.read(cx).values(cx);
        if let Err(error) = edit::save_environment(&root, &name, &variables, &secrets) {
            self.error = Some(format!("Not saved: {error}"));
            cx.notify();
            return false;
        }
        let values = secrets
            .iter()
            .filter(|s| !s.name.is_empty() && !s.value.is_empty())
            .map(|s: &KeyValue| (s.name.clone(), s.value.clone()))
            .collect();
        let stored = self.session.update(cx, |session, _| {
            session
                .secrets
                .entry(root)
                .or_default()
                .insert(name, values);
            session.store.save_secrets(&session.secrets)
        });
        self.error = stored
            .err()
            .map(|e| format!("Secret values not saved: {e}"));
        self.edited = false;
        cx.emit(Saved);
        cx.notify();
        true
    }

    fn create(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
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
        let (Some(name), Some(root)) = (self.selected.clone(), self.session.read(cx).root.clone())
        else {
            return;
        };
        let removed = edit::environment_file(&root, &name).and_then(std::fs::remove_file);
        match removed {
            Ok(()) => {
                self.session.update(cx, |session, _| {
                    if let Some(values) = session.secrets.get_mut(&root) {
                        values.remove(&name);
                        let _ = session.store.save_secrets(&session.secrets);
                    }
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
                    .child(div().pt_2().text_color(muted).child("Variables"))
                    .child(self.variables.clone())
                    .child(div().pt_3().text_color(muted).child(
                        "Secrets (values stay on this computer, unencrypted, \
                             outside the collection)",
                    ))
                    .child(self.secrets.clone()),
            });

        h_flex().size_full().items_start().child(list).child(editor)
    }
}
