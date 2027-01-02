//! The window that names an environment's secrets in a secret manager, and
//! says which file holds the keys to it.

use crate::ui::bruno;
use crate::ui::bruno::BrunoDialog as _;
use std::path::{Path, PathBuf};

use brusso_run::{
    collection::Collection,
    edit,
    secrets::{External, PROVIDERS},
};
use gpui::{
    div, px, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Task, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    h_flex,
    input::{Input, InputState},
    menu::DropdownMenu as _,
    v_flex, ActiveTheme as _, Sizable as _, WindowExt as _,
};

use super::{rows::RowsEditor, session::Session, theme};

struct Form {
    root: PathBuf,
    session: Entity<Session>,
    environment: String,
    provider: &'static str,
    rows: Entity<RowsEditor>,
    file: Entity<InputState>,
    /// What happened, and whether it went wrong.
    note: Vec<(String, bool)>,
    fetching: Option<Task<()>>,
}

fn environments(root: &Path) -> Vec<brusso_run::collection::EnvironmentFile> {
    Collection::open(root)
        .map(|c| c.environments)
        .unwrap_or_default()
}

impl Form {
    fn save(&mut self, cx: &mut Context<Self>) -> bool {
        let external = External {
            provider: self.provider.to_string(),
            entries: self.rows.read(cx).values(cx),
        };
        let external = (!external.entries.is_empty()).then_some(external);
        let file = self.file.read(cx).value().trim().to_string();
        if let Err(error) =
            edit::set_external_secrets(&self.root, &self.environment, external.as_ref())
        {
            self.note = vec![(format!("Not saved: {error}"), true)];
            cx.notify();
            return false;
        }
        let root = self.root.clone();
        let environments = environments(&root);
        let stored = self.session.update(cx, |session, cx| {
            if file.is_empty() {
                session.settings.secret_files.remove(&root);
            } else {
                session
                    .settings
                    .secret_files
                    .insert(root.clone(), PathBuf::from(&file));
            }
            let stored = session.store.save_settings(&session.settings);
            session.use_secrets(&environments);
            cx.notify();
            stored
        });
        self.note = vec![match stored {
            Ok(()) => ("Saved.".to_string(), false),
            Err(error) => (format!("The file path was not saved: {error}"), true),
        }];
        cx.notify();
        true
    }

    /// Saves, then asks the secret manager again and names what it gave.
    fn fetch(&mut self, cx: &mut Context<Self>) {
        if !self.save(cx) {
            return;
        }
        let session = self.session.read(cx);
        let (Some(source), Ok(context)) = (session.external.clone(), session.context()) else {
            self.note = vec![(
                "Add a secret and choose the file with the keys first.".to_string(),
                true,
            )];
            return cx.notify();
        };
        source.forget();
        let started = crate::runner::spawn(async move {
            let errors = context.fetch_secrets().await;
            let names: Vec<String> = source
                .values()
                .into_iter()
                .map(|(name, _)| name)
                .filter(|name| !name.starts_with("$secrets."))
                .collect();
            (names, errors)
        });
        self.note = vec![("Fetching…".to_string(), false)];
        self.fetching = Some(cx.spawn(async move |this, cx| {
            let result = match started {
                Ok(in_flight) => in_flight.await,
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |this, cx| {
                this.fetching = None;
                this.note = match result {
                    Ok((names, errors)) => {
                        let mut note: Vec<(String, bool)> =
                            errors.into_iter().map(|e| (e, true)).collect();
                        if !names.is_empty() {
                            let names = names
                                .iter()
                                .map(|n| format!("{{{{{n}}}}}"))
                                .collect::<Vec<_>>()
                                .join("  ");
                            note.push((format!("Ready to use: {names}"), false));
                        } else if note.is_empty() {
                            note.push(("Nothing was fetched.".to_string(), true));
                        }
                        note
                    }
                    Err(error) => vec![(error, true)],
                };
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        let file = self.file.clone();
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(mut paths))) = paths.await else {
                return;
            };
            if let Some(path) = paths.pop() {
                let _ = file.update_in(cx, |input, window, cx| {
                    input.set_value(path.display().to_string(), window, cx)
                });
            }
        })
        .detach();
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let red = theme::status_color(500, cx.theme().is_dark());
        let label = PROVIDERS
            .iter()
            .find(|(id, _)| *id == self.provider)
            .map_or(self.provider, |(_, label)| label);
        let (second, hint) = match self.provider {
            "aws-secrets-manager" => (
                "Value = the secret's name in AWS",
                "BRUNO_AWS_ACCESS_KEY_ID, BRUNO_AWS_SECRET_ACCESS_KEY, BRUNO_AWS_REGION",
            ),
            "azure-key-vault" => (
                "Value = the Key Vault's name; all its secrets are fetched",
                "BRUNO_AZURE_TENANT_ID, BRUNO_AZURE_CLIENT_ID, BRUNO_AZURE_CLIENT_SECRET \
                 (or BRUNO_AZURE_AUTH_METHOD=cli)",
            ),
            "gcp-secrets-manager" => (
                "Value = the project ID; all its secrets are fetched",
                "BRUNO_GCP_SECRETS_MANAGER_CLIENT_EMAIL, …_PRIVATE_KEY (from a service \
                 account key)",
            ),
            "one-password" => (
                "Value = the reference, op://vault/item/field",
                "BRUNO_ONE_PASSWORD_SERVICE_ACCOUNT_TOKEN, and the 1Password CLI (op) installed",
            ),
            _ => (
                "Value = the API path, such as secret/data/api (KV 2) or secret/api (KV 1)",
                "BRUNO_HASHICORP_VAULT_SERVER_URL and …_TOKEN (or …_APPROLE_ROLE_ID and \
                 …_APPROLE_SECRET_ID)",
            ),
        };
        let this = cx.entity();
        let provider = self.provider;
        v_flex()
            .gap_2()
            .child(div().text_color(muted).child(SharedString::from(format!(
                "Environment “{}”. Only names are written into the collection; values stay in \
                 memory.",
                self.environment
            ))))
            .child(
                h_flex().gap_2().items_center().child("Provider").child(
                    Button::new("provider")
                        .outline()
                        .small()
                        .dropdown_caret(true)
                        .label(SharedString::from(label.to_string()))
                        .dropdown_menu(move |mut menu, _, _| {
                            for (id, label) in PROVIDERS {
                                let this = this.clone();
                                menu = menu.item(bruno::choice(label, id == provider).on_click(
                                    move |_, _, cx| {
                                        this.update(cx, |this, cx| {
                                            this.provider = id;
                                            cx.notify();
                                        })
                                    },
                                ));
                            }
                            menu
                        }),
                ),
            )
            .child(div().text_color(muted).child(SharedString::from(format!(
                "Name = how requests use it, {}. {second}.",
                match provider {
                    "one-password" => "{{name}}",
                    "gcp-secrets-manager" => "{{name.secret-id}}",
                    _ => "{{name.key}}",
                }
            ))))
            .child(
                div()
                    .id("secret-rows")
                    .max_h(px(220.))
                    .overflow_y_scroll()
                    .child(self.rows.clone()),
            )
            .child(div().child("File with the keys (KEY=value lines, kept out of the collection)"))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.file).small()))
                    .child(
                        Button::new("browse")
                            .outline()
                            .small()
                            .label("Browse…")
                            .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(SharedString::from(format!("It needs: {hint}"))),
            )
            .children(self.note.iter().map(|(text, failed)| {
                let line = div().child(SharedString::from(text.clone()));
                if *failed {
                    line.text_color(red)
                } else {
                    line
                }
            }))
    }
}

/// Opens the window for the chosen environment, or says that one is needed.
pub fn open(
    root: PathBuf,
    session: Entity<Session>,
    window: &mut Window,
    cx: &mut App,
) -> Result<(), String> {
    let environment = session
        .read(cx)
        .env_name
        .clone()
        .ok_or("Choose an environment first: secrets belong to one.")?;
    let external = environments(&root)
        .into_iter()
        .find(|e| e.name == environment)
        .and_then(|e| e.external);
    let provider = external.as_ref().and_then(|e| {
        PROVIDERS
            .iter()
            .find(|(id, _)| *id == e.provider)
            .map(|(id, _)| *id)
    });
    if let (Some(external), None) = (&external, provider) {
        return Err(format!(
            "This environment uses {}, which Brusso cannot fetch from.",
            external.provider
        ));
    }
    let entries = external.map(|e| e.entries).unwrap_or_default();
    let mut entries = entries;
    entries.push(brusso_bru::KeyValue {
        name: String::new(),
        value: String::new(),
        enabled: true,
        description: String::new(),
    });
    let rows = cx.new(|cx| RowsEditor::new("secrets", false, &entries, window, cx));
    let chosen = session.read(cx).settings.secret_files.get(&root).cloned();
    let file = cx.new(|cx| {
        let mut state = InputState::new(window, cx).placeholder("/home/you/brusso-secrets.env");
        if let Some(chosen) = chosen {
            state.set_value(chosen.display().to_string(), window, cx);
        }
        state
    });
    let view = cx.new(|_| Form {
        root,
        session,
        environment,
        provider: provider.unwrap_or(PROVIDERS[0].0),
        rows,
        file,
        note: Vec::new(),
        fetching: None,
    });
    window.open_dialog(cx, move |dialog, _, _| {
        let save = view.clone();
        let fetch = view.clone();
        dialog
            .bruno("Secret manager")
            .w(px(720.))
            .child(view.clone())
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("close")
                            .ghost()
                            .label("Close")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(Button::new("fetch").outline().label("Fetch now").on_click(
                        move |_, _, cx| {
                            fetch.update(cx, |form, cx| form.fetch(cx));
                        },
                    ))
                    .child(Button::new("save").primary().label("Save").on_click(
                        move |_, _, cx| {
                            save.update(cx, |form, cx| {
                                form.save(cx);
                            });
                        },
                    )),
            )
    });
    Ok(())
}
