//! The AI window: writes a script, tests or documentation for the request in
//! the tab, shows it, and puts it into the request only when asked to.

use crate::ui::bruno;
use crate::ui::bruno::BrunoDialog as _;
use brusso_run::{
    ai::{self, Ask, Kind, Settings, AUTOCOMPLETE_MODEL, DEFAULT_MODEL, PROVIDERS},
    report::ReportOptions,
};
use gpui::{
    div, px, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Task, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    dialog::DialogFooter,
    h_flex,
    input::{Editor, EditorState, Input, InputEvent, InputState},
    menu::DropdownMenu as _,
    v_flex, ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
};

use super::{request::RequestPanel, session::Session, theme};

struct Form {
    panel: Entity<RequestPanel>,
    session: Entity<Session>,
    kind: Kind,
    settings: Settings,
    model: Entity<InputState>,
    autocomplete_model: Entity<InputState>,
    base_url: Entity<InputState>,
    api_key: Entity<InputState>,
    wish: Entity<InputState>,
    result: Entity<EditorState>,
    show_settings: bool,
    include_response: bool,
    /// What went wrong.
    note: Option<String>,
    working: Option<Task<()>>,
}

impl Form {
    fn settings(&self, cx: &App) -> Settings {
        let read = |input: &Entity<InputState>| input.read(cx).value().trim().to_string();
        Settings {
            provider: self.settings.provider.clone(),
            model: read(&self.model),
            base_url: read(&self.base_url),
            api_key: read(&self.api_key),
            autocomplete: self.settings.autocomplete,
            autocomplete_model: read(&self.autocomplete_model),
        }
    }

    fn choose_provider(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.provider == id {
            return;
        }
        self.settings.provider = id.to_string();
        let model = self.model.read(cx).value().trim().to_string();
        let model = match id {
            "anthropic" => DEFAULT_MODEL.to_string(),
            _ if model.starts_with("claude-") => String::new(),
            _ => model,
        };
        self.model
            .update(cx, |input, cx| input.set_value(model, window, cx));
        // A key or address of one provider is not sent to another.
        for input in [&self.api_key, &self.base_url, &self.autocomplete_model] {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        cx.notify();
    }

    /// Turning suggestions on or off takes effect at once.
    fn set_autocomplete(&mut self, on: bool, cx: &mut Context<Self>) {
        self.settings.autocomplete = on;
        self.settings = self.settings(cx);
        self.note = self
            .session
            .read(cx)
            .store
            .save_ai(&self.settings)
            .err()
            .map(|error| format!("The settings were not saved: {error}"));
        cx.notify();
    }

    fn generate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.working.is_some() {
            return;
        }
        self.note = None;
        self.settings = self.settings(cx);
        let settings = self.settings.clone();
        if let Err(error) = self.session.read(cx).store.save_ai(&settings) {
            self.note = Some(format!("The settings were not saved: {error}"));
        }
        let context = match self.session.read(cx).context() {
            Ok(context) => context,
            Err(error) => {
                self.note = Some(error);
                return cx.notify();
            }
        };
        let proxy = self.session.read(cx).settings.proxy.clone();
        let (request, current) = {
            let panel = self.panel.read(cx);
            let request =
                panel.describe(self.include_response, &ReportOptions::for_context(&context));
            (request, panel.text_of(self.kind.block()))
        };
        let ask = Ask {
            kind: self.kind,
            wish: self.wish.read(cx).value().to_string(),
            request,
            current,
        };
        let client = context.client.clone();
        let started =
            crate::runner::spawn(
                async move { ai::generate(&settings, &client, &proxy, &ask).await },
            );
        self.working = Some(cx.spawn_in(window, async move |this, cx| {
            let result = match started {
                Ok(in_flight) => in_flight.await.and_then(|r| r),
                Err(error) => Err(error),
            };
            let _ = this.update_in(cx, |this, window, cx| {
                this.working = None;
                match result {
                    Ok(text) => this
                        .result
                        .update(cx, |editor, cx| editor.set_value(text, window, cx)),
                    Err(error) => this.note = Some(error),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let red = theme::status_color(500, cx.theme().is_dark());
        let this = cx.entity();
        let kind = self.kind;
        let kind_label = Kind::ALL
            .iter()
            .find(|(k, _)| *k == kind)
            .map_or("", |(_, label)| label);
        let provider = self.settings.provider.clone();
        let provider_label = PROVIDERS
            .iter()
            .find(|(id, _)| *id == provider)
            .map_or("", |(_, label)| label);

        let kinds = {
            let this = this.clone();
            Button::new("ai-kind")
                .outline()
                .small()
                .dropdown_caret(true)
                .label(kind_label)
                .dropdown_menu(move |mut menu, _, _| {
                    for (value, label) in Kind::ALL {
                        let this = this.clone();
                        menu = menu.item(bruno::choice(label, value == kind).on_click(
                            move |_, _, cx| {
                                this.update(cx, |this, cx| {
                                    this.kind = value;
                                    cx.notify();
                                })
                            },
                        ));
                    }
                    menu
                })
        };

        let mut view = v_flex().gap_2().child(
            h_flex()
                .gap_2()
                .items_center()
                .child("Write")
                .child(kinds)
                .child(div().flex_1())
                .child(div().text_color(muted).child(provider_label))
                .child(
                    Button::new("ai-settings")
                        .ghost()
                        .small()
                        .label(if self.show_settings {
                            "Hide settings"
                        } else {
                            "Settings"
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_settings = !this.show_settings;
                            cx.notify();
                        })),
                ),
        );

        if self.show_settings {
            let this = this.clone();
            let chosen = provider.clone();
            let row = |label: &'static str, input: &Entity<InputState>| {
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().w(px(90.)).child(label))
                    .child(div().flex_1().child(Input::new(input).small()))
            };
            let hint = match provider.as_str() {
                "anthropic" => "Empty key: ANTHROPIC_API_KEY or an `ant auth login` sign-in.",
                "openai" => "Empty key: OPENAI_API_KEY.",
                _ => "The address ends in /v1, such as http://localhost:11434/v1.",
            };
            view =
                view.child(
                    v_flex()
                        .gap_1()
                        .p_2()
                        .border_1()
                        .border_color(cx.theme().border)
                        .rounded_md()
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(div().w(px(90.)).child("Provider"))
                                .child(
                                    Button::new("ai-provider")
                                        .outline()
                                        .small()
                                        .dropdown_caret(true)
                                        .label(provider_label)
                                        .dropdown_menu(move |mut menu, _, _| {
                                            for (id, label) in PROVIDERS {
                                                let this = this.clone();
                                                menu = menu.item(
                                                    bruno::choice(label, id == chosen).on_click(
                                                        move |_, window, cx| {
                                                            this.update(cx, |this, cx| {
                                                                this.choose_provider(id, window, cx)
                                                            })
                                                        },
                                                    ),
                                                );
                                            }
                                            menu
                                        }),
                                ),
                        )
                        .child(row("Model", &self.model))
                        .child(row("API key", &self.api_key))
                        .child(row("Address", &self.base_url))
                        .child(div().text_xs().text_color(muted).child(hint))
                        .child(
                            Checkbox::new("ai-autocomplete")
                                .label("Suggest while typing scripts and tests (Tab takes it)")
                                .checked(self.settings.autocomplete)
                                .on_click(cx.listener(|this, on: &bool, _, cx| {
                                    this.set_autocomplete(*on, cx)
                                })),
                        )
                        .children(self.settings.autocomplete.then(|| {
                            v_flex()
                                .gap_1()
                                .child(row("Fast model", &self.autocomplete_model))
                                .child(div().text_xs().text_color(muted).child(
                                    "Each pause in typing sends the script and the request, \
                                 without secrets, and is billed to your key.",
                                ))
                        }))
                        .child(div().text_xs().text_color(muted).child(
                            "A key typed here is kept unencrypted in Brusso’s settings folder, \
                         readable only by you.",
                        )),
                );
        }

        view = view
            .child(Input::new(&self.wish).small())
            .child(
                Checkbox::new("ai-response")
                    .label("Also send the last response")
                    .checked(self.include_response)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        this.include_response = *on;
                        cx.notify();
                    })),
            )
            .child(div().text_xs().text_color(muted).child(
                "Sends the method, address, header names, body and the current text. Header \
                 and query values, authentication and secret variables are left out.",
            ))
            .child(
                h_flex().child(
                    Button::new("ai-generate")
                        .primary()
                        .small()
                        .label(if self.working.is_some() {
                            "Writing…"
                        } else {
                            "Generate"
                        })
                        .disabled(self.working.is_some())
                        .on_click(cx.listener(|this, _, window, cx| this.generate(window, cx))),
                ),
            );
        if let Some(note) = &self.note {
            view = view.child(
                div()
                    .text_color(red)
                    .child(SharedString::from(note.clone())),
            );
        }
        view.child(div().h(px(220.)).child(Editor::new(&self.result).h_full()))
    }
}

/// Opens the window for `panel`, starting with `kind`.
pub fn open(
    panel: Entity<RequestPanel>,
    session: Entity<Session>,
    kind: Kind,
    window: &mut Window,
    cx: &mut App,
) {
    let settings = session.read(cx).store.ai();
    let input = |value: &str,
                 placeholder: &'static str,
                 masked: bool,
                 window: &mut Window,
                 cx: &mut App| {
        let value = value.to_string();
        cx.new(|cx| {
            let mut state = InputState::new(window, cx)
                .placeholder(placeholder)
                .masked(masked);
            state.set_value(value, window, cx);
            state
        })
    };
    let model = input(&settings.model, "Model name", false, window, cx);
    let autocomplete_model = input(
        &settings.autocomplete_model,
        match settings.provider.as_str() {
            "anthropic" => AUTOCOMPLETE_MODEL,
            _ => "The model above",
        },
        false,
        window,
        cx,
    );
    let base_url = input(&settings.base_url, "The provider’s own", false, window, cx);
    let api_key = input(&settings.api_key, "API key", true, window, cx);
    let wish = input("", "What should it do? (optional)", false, window, cx);
    let result = cx.new(|cx| {
        EditorState::new(window, cx).language(if kind == Kind::Docs {
            "markdown"
        } else {
            "javascript"
        })
    });
    // Settings open by themselves until there is something to use.
    let show_settings = settings.model.is_empty();
    let view = cx.new(|cx: &mut Context<Form>| {
        cx.subscribe(
            &autocomplete_model,
            |this: &mut Form, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.set_autocomplete(this.settings.autocomplete, cx);
                }
            },
        )
        .detach();
        Form {
            panel,
            session,
            kind,
            settings,
            model,
            autocomplete_model: autocomplete_model.clone(),
            base_url,
            api_key,
            wish,
            result,
            show_settings,
            include_response: false,
            note: None,
            working: None,
        }
    });
    window.open_dialog(cx, move |dialog, _, cx| {
        let empty = view.read(cx).result.read(cx).value().trim().is_empty();
        let put = |id: &'static str, label: &'static str, append: bool| {
            let form = view.clone();
            let button = Button::new(id).label(label).disabled(empty);
            let button = if append {
                button.outline()
            } else {
                button.primary()
            };
            button.on_click(move |_, window, cx| {
                let (panel, kind, text) = {
                    let form = form.read(cx);
                    let text = form.result.read(cx).value().to_string();
                    (form.panel.clone(), form.kind, text)
                };
                if text.trim().is_empty() {
                    return;
                }
                panel.update(cx, |panel, cx| {
                    panel.put_text(kind.block(), &text, append, window, cx)
                });
                window.close_dialog(cx);
            })
        };
        dialog
            .bruno("AI assistant")
            .w(px(760.))
            .child(view.clone())
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("close")
                            .ghost()
                            .label("Close")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(put("ai-append", "Add below", true))
                    .child(put("ai-replace", "Replace", false)),
            )
    });
}
