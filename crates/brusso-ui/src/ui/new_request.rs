//! The "New request" window: an HTTP or GraphQL request from scratch, or one
//! read from a `curl` command.

use crate::ui::bruno;
use crate::ui::bruno::BrunoDialog as _;
use std::path::PathBuf;
use std::rc::Rc;

use brusso_run::{
    curl::{self, Curl},
    draft, edit,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, App, AppContext as _, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    h_flex,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    menu::DropdownMenu as _,
    radio::Radio,
    v_flex, ActiveTheme as _, WindowExt as _,
};

use super::theme;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Http,
    Graphql,
    Socket,
    Grpc,
    Curl,
}

const KINDS: [(Kind, &str); 5] = [
    (Kind::Http, "HTTP"),
    (Kind::Graphql, "GraphQL"),
    (Kind::Socket, "WebSocket"),
    (Kind::Grpc, "gRPC"),
    (Kind::Curl, "From cURL"),
];

/// The created file, and anything to tell the user about it.
type Created = Rc<dyn Fn(PathBuf, Option<String>, &mut Window, &mut App)>;

struct Form {
    folder: PathBuf,
    kind: Kind,
    method: &'static str,
    name: Entity<InputState>,
    url: Entity<InputState>,
    command: Entity<TextareaState>,
    error: Option<String>,
    created: Created,
}

/// A name for a request that was not given one: the end of its path.
fn name_from_url(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or_default();
    let path = path.split_once("://").map_or(path, |(_, rest)| rest);
    path.split('/')
        .rev()
        .find(|part| !part.is_empty())
        .unwrap_or("request")
        .replace(['{', '}', ':'], "")
}

impl Form {
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.name.read(cx).value().trim().to_string();
        let spec = match self.kind {
            Kind::Curl => curl::parse(&self.command.read(cx).value()),
            Kind::Http | Kind::Graphql | Kind::Socket | Kind::Grpc => Ok(Curl {
                method: if self.kind == Kind::Graphql {
                    "POST".to_string()
                } else {
                    self.method.to_string()
                },
                url: self.url.read(cx).value().trim().to_string(),
                ..Curl::default()
            }),
        };
        let result = spec.and_then(|spec| {
            let name = if typed.is_empty() && self.kind == Kind::Curl {
                name_from_url(&spec.url)
            } else if typed.is_empty() {
                return Err("Give the request a name.".to_string());
            } else {
                typed
            };
            let created = match self.kind {
                Kind::Socket => edit::new_socket_request(&self.folder, &name, &spec.url),
                Kind::Grpc => edit::new_grpc_request(&self.folder, &name, &spec.url),
                _ => edit::new_request_from(&self.folder, &name, &spec, self.kind == Kind::Graphql),
            };
            let file = created.map_err(|error| match error.kind() {
                std::io::ErrorKind::AlreadyExists => {
                    format!("A request named `{name}` already exists.")
                }
                _ => error.to_string(),
            })?;
            let note = (!spec.ignored.is_empty())
                .then(|| format!("cURL options not used: {}", spec.ignored.join(" ")));
            Ok((file, note))
        });
        match result {
            Ok((file, note)) => {
                window.close_dialog(cx);
                let created = self.created.clone();
                // The dialog must be gone before a tab takes the focus.
                window.defer(cx, move |window, cx| created(file, note, window, cx));
            }
            Err(error) => {
                self.error = Some(error);
                cx.notify();
            }
        }
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let dark = cx.theme().is_dark();
        let label = |text: &'static str| div().pb_1().text_color(muted).child(text);
        let this = cx.entity();
        let method = self.method;

        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_4()
                    .children(KINDS.iter().enumerate().map(|(i, &(kind, text))| {
                        Radio::new(("kind", i))
                            .label(text)
                            .checked(self.kind == kind)
                            .on_click(cx.listener(move |this, _: &bool, window, cx| {
                                this.kind = kind;
                                this.error = None;
                                if kind == Kind::Curl {
                                    this.command.update(cx, |c, cx| c.focus(window, cx));
                                }
                                cx.notify();
                            }))
                    })),
            )
            .child(
                v_flex()
                    .child(label(if self.kind == Kind::Curl {
                        "Request name (optional)"
                    } else {
                        "Request name"
                    }))
                    .child(Input::new(&self.name)),
            )
            .map(|form| match self.kind {
                Kind::Curl => form.child(
                    v_flex()
                        .child(label("cURL command"))
                        .child(Textarea::new(&self.command).h(px(160.))),
                ),
                Kind::Http | Kind::Graphql | Kind::Socket | Kind::Grpc => form.child(
                    v_flex().child(label("URL")).child(
                        h_flex()
                            .gap_2()
                            .when(self.kind == Kind::Http, |row| {
                                row.child(
                                    Button::new("method")
                                        .outline()
                                        .dropdown_caret(true)
                                        .child(
                                            div()
                                                .w(px(52.))
                                                .text_color(theme::method_color(method, dark))
                                                .child(method),
                                        )
                                        .dropdown_menu(move |mut menu, _, _| {
                                            for choice in draft::METHODS {
                                                let this = this.clone();
                                                menu = menu.item(
                                                    bruno::choice(choice, method == choice)
                                                        .on_click(move |_, _, cx| {
                                                            this.update(cx, |this, cx| {
                                                                this.method = choice;
                                                                cx.notify();
                                                            })
                                                        }),
                                                );
                                            }
                                            menu
                                        }),
                                )
                            })
                            .child(div().flex_1().min_w_0().child(Input::new(&self.url))),
                    ),
                ),
            })
            .children(self.error.clone().map(|error| {
                div()
                    .id("new-request-error")
                    .max_h(px(60.))
                    .overflow_y_scroll()
                    .text_color(theme::status_color(500, dark))
                    .child(SharedString::from(error))
            }))
    }
}

/// Opens the window; `created` runs once the file exists.
/// `kind` is the choice it opens on, counted from 0 as listed in the dialog.
pub fn open(
    folder: PathBuf,
    kind: usize,
    window: &mut Window,
    cx: &mut App,
    created: impl Fn(PathBuf, Option<String>, &mut Window, &mut App) + 'static,
) {
    let name = cx.new(|cx| InputState::new(window, cx).placeholder("Request name"));
    let url = cx.new(|cx| InputState::new(window, cx).placeholder("https://"));
    let command = cx
        .new(|cx| TextareaState::new(window, cx).placeholder("curl https://api.example.com/users"));
    let form = cx.new(|_| Form {
        folder,
        kind: KINDS.get(kind).map_or(Kind::Http, |k| k.0),
        method: "GET",
        name: name.clone(),
        url: url.clone(),
        command,
        error: None,
        created: Rc::new(created),
    });
    // Enter in either line is the same as the button.
    for input in [&name, &url] {
        let form = form.downgrade();
        window
            .subscribe(input, cx, move |_, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) && window.has_active_dialog(cx) {
                    if let Some(form) = form.upgrade() {
                        form.update(cx, |form, cx| form.submit(window, cx));
                    }
                }
            })
            .detach();
    }

    let body = form.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let form = body.clone();
        dialog
            .bruno("New request")
            .w(px(560.))
            .child(body.clone())
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("cancel")
                            .ghost()
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(Button::new("create").primary().label("Create").on_click(
                        move |_, window, cx| form.update(cx, |form, cx| form.submit(window, cx)),
                    )),
            )
    });
    name.update(cx, |name, cx| name.focus(window, cx));
}
