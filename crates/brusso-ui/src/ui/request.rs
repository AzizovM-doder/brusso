//! One open request: URL bar, request pane and response pane.

use std::path::{Path, PathBuf};

use brusso_bru::{Content, Document, Item, KeyValue};
use brusso_http::{prepare_in, variables, Body, Client, PartData, Request};
use gpui::{
    div, prelude::FluentBuilder as _, px, AnyElement, AppContext as _, Context, Entity,
    EventEmitter, InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex, h_resizable,
    input::{Editor, EditorState, Input, InputEvent, InputState},
    menu::{DropdownMenu as _, PopupMenuItem},
    resizable_panel,
    tab::{Tab, TabBar},
    v_flex, ActiveTheme as _, Disableable as _, Sizable as _,
};

use super::{
    multipart::MultipartEditor,
    rows::{RowsChanged, RowsEditor},
    theme,
};
use crate::{draft, response, runner, save};

/// What the open collection contributes to a request.
#[derive(Default)]
pub struct Session {
    pub client: Option<Client>,
    pub environment: Option<brusso_bru::Environment>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RequestTab {
    Params,
    Body,
    Headers,
    Auth,
    Vars,
    Script,
    Assert,
    Tests,
}

const REQUEST_TABS: [(RequestTab, &str); 8] = [
    (RequestTab::Params, "Params"),
    (RequestTab::Body, "Body"),
    (RequestTab::Headers, "Headers"),
    (RequestTab::Auth, "Auth"),
    (RequestTab::Vars, "Vars"),
    (RequestTab::Script, "Script"),
    (RequestTab::Assert, "Assert"),
    (RequestTab::Tests, "Tests"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResponseTab {
    Response,
    Headers,
    Timeline,
    Tests,
}

const RESPONSE_TABS: [(ResponseTab, &str); 4] = [
    (ResponseTab::Response, "Response"),
    (ResponseTab::Headers, "Headers"),
    (ResponseTab::Timeline, "Timeline"),
    (ResponseTab::Tests, "Tests"),
];

enum Exchange {
    Idle,
    /// Dropping the task cancels the request.
    Sending(#[allow(dead_code)] Task<()>),
    Done(Box<Received>),
    Failed(String),
}

struct Received {
    status: u16,
    status_text: String,
    elapsed_ms: u128,
    size: usize,
    headers: Vec<(String, String)>,
    note: Option<String>,
}

/// What was last sent, for the Timeline tab.
struct Sent {
    summary: String,
    notices: Vec<String>,
}

/// The user wants the request read from disk again, dropping the edits.
pub struct Reload;

pub struct RequestPanel {
    session: Entity<Session>,
    path: PathBuf,
    /// The folder of the collection; relative file paths start there.
    collection: Option<PathBuf>,
    doc: Document,
    original: Document,
    /// The text of the file as last read or written.
    source: String,
    save_error: Option<save::SaveError>,

    url: Entity<InputState>,
    query: Entity<RowsEditor>,
    path_params: Entity<RowsEditor>,
    headers: Entity<RowsEditor>,
    vars: Entity<RowsEditor>,
    body: Entity<EditorState>,
    multipart: Entity<MultipartEditor>,
    auth: Vec<AuthField>,

    request_tab: RequestTab,
    response_tab: ResponseTab,
    exchange: Exchange,
    sent: Option<Sent>,
    response_body: Entity<EditorState>,

    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Reload> for RequestPanel {}

struct AuthField {
    mode: &'static str,
    key: &'static str,
    label: &'static str,
    state: Entity<InputState>,
}

const AUTH_FIELDS: [(&str, &str, &str); 5] = [
    ("basic", "username", "Username"),
    ("basic", "password", "Password"),
    ("bearer", "token", "Token"),
    ("apikey", "key", "Key"),
    ("apikey", "value", "Value"),
];

fn language_for(mode: &str) -> &'static str {
    match mode {
        "json" => "json",
        _ => "text",
    }
}

/// The body modes edited as free text.
fn is_text_mode(mode: &str) -> bool {
    matches!(mode, "json" | "text" | "xml")
}

fn dictionary(doc: &Document, block: &str) -> Vec<KeyValue> {
    doc.entries(block).iter().map(KeyValue::from).collect()
}

impl RequestPanel {
    pub fn new(
        session: Entity<Session>,
        path: PathBuf,
        collection: Option<PathBuf>,
        source: String,
        doc: Document,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut subscriptions = Vec::new();

        let url_value = doc.url().unwrap_or_default().to_string();
        let url = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://")
                .default_value(url_value)
        });
        subscriptions.push(cx.subscribe_in(
            &url,
            window,
            |this, url, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let value = url.read(cx).value();
                    draft::set_url(&mut this.doc, &value);
                    let query = this.doc.query_params();
                    let path = this.doc.path_params();
                    this.query.update(cx, |e, cx| e.set(&query, window, cx));
                    this.path_params
                        .update(cx, |e, cx| e.set(&path, window, cx));
                    cx.notify();
                }
                // Ctrl+Enter arrives as the `SendRequest` action instead.
                InputEvent::PressEnter {
                    secondary: false, ..
                } => this.send(window, cx),
                _ => {}
            },
        ));

        let mut table = |id, fixed, rows: Vec<KeyValue>, window: &mut Window| {
            cx.new(|cx| RowsEditor::new(id, fixed, &rows, window, cx))
        };
        let query = table("query", false, doc.query_params(), window);
        let path_params = table("path", true, doc.path_params(), window);
        let headers = table("headers", false, doc.headers(), window);
        let vars = table("vars", false, dictionary(&doc, "vars:pre-request"), window);

        subscriptions.push(cx.subscribe_in(
            &query,
            window,
            |this, editor, _: &RowsChanged, window, cx| {
                let rows = editor.read(cx).values(cx);
                draft::set_query_params(&mut this.doc, &rows);
                let url = this.doc.url().unwrap_or_default().to_string();
                this.url
                    .update(cx, |input, cx| input.set_value(url, window, cx));
                cx.notify();
            },
        ));
        for (editor, block) in [
            (&path_params, "params:path"),
            (&headers, "headers"),
            (&vars, "vars:pre-request"),
        ] {
            subscriptions.push(
                cx.subscribe(editor, move |this, editor, _: &RowsChanged, cx| {
                    let rows = editor.read(cx).values(cx);
                    draft::set_rows(&mut this.doc, block, &rows);
                    cx.notify();
                }),
            );
        }

        let mode = doc.body_mode().to_string();
        let body_value = doc.body(&mode).unwrap_or_default().to_string();
        let body = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language_for(&mode))
                .default_value(body_value)
        });
        subscriptions.push(cx.subscribe(&body, |this, body, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let mode = this.doc.body_mode().to_string();
                if is_text_mode(&mode) {
                    let text = body.read(cx).value();
                    draft::set_body(&mut this.doc, &mode, &text);
                    cx.notify();
                }
            }
        }));

        let multipart = cx.new(|cx| {
            MultipartEditor::new(collection.clone(), draft::multipart_rows(&doc), window, cx)
        });
        subscriptions.push(
            cx.subscribe(&multipart, |this, editor, _: &RowsChanged, cx| {
                let rows = editor.read(cx).values(cx);
                draft::set_multipart(&mut this.doc, &rows);
                cx.notify();
            }),
        );

        let auth = AUTH_FIELDS
            .iter()
            .map(|&(mode, key, label)| {
                let block = format!("auth:{mode}");
                let value = doc.get(&block, key).unwrap_or_default().to_string();
                let state = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(label)
                        .masked(key == "password" || mode == "bearer")
                        .default_value(value)
                });
                subscriptions.push(cx.subscribe(
                    &state,
                    move |this, state, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            let value = state.read(cx).value();
                            draft::set_field(&mut this.doc, &block, key, &value);
                            cx.notify();
                        }
                    },
                ));
                AuthField {
                    mode,
                    key,
                    label,
                    state,
                }
            })
            .collect();

        let response_body = cx.new(|cx| EditorState::new(window, cx).language("text"));
        let request_tab = if mode == "none" {
            RequestTab::Params
        } else {
            RequestTab::Body
        };

        RequestPanel {
            session,
            path,
            collection,
            original: doc.clone(),
            doc,
            source,
            save_error: None,
            url,
            query,
            path_params,
            headers,
            vars,
            body,
            multipart,
            auth,
            request_tab,
            response_tab: ResponseTab::Response,
            exchange: Exchange::Idle,
            sent: None,
            response_body,
            _subscriptions: subscriptions,
        }
    }

    /// Whether the request differs from the file.
    pub fn is_edited(&self) -> bool {
        self.doc != self.original
    }

    pub fn method(&self) -> Option<String> {
        self.doc.method()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// `meta.name`, otherwise the path of the file.
    pub fn name(&self) -> String {
        self.doc
            .name()
            .map(str::to_string)
            .unwrap_or_else(|| self.path.display().to_string())
    }

    /// Writes the edits to the file. `overwrite` also replaces a file that
    /// changed on disk meanwhile.
    pub fn save(&mut self, overwrite: bool, cx: &mut Context<Self>) {
        // An untouched request is never written, whatever is on disk now.
        if !self.is_edited() {
            self.save_error = None;
            cx.notify();
            return;
        }
        match save::save(&self.path, &self.doc, &self.source, overwrite) {
            Ok(written) => {
                self.source = written;
                self.original = self.doc.clone();
                self.save_error = None;
            }
            Err(error) => self.save_error = Some(error),
        }
        cx.notify();
    }

    /// The name, the edit marker and whatever saving has to say.
    fn title_bar(&self, name: String, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let dark = cx.theme().is_dark();
        let conflict = self.save_error.as_ref().is_some_and(|e| e.can_overwrite());
        h_flex()
            .px_3()
            .pt_2()
            .gap_2()
            .items_center()
            .child(name)
            .when(self.is_edited(), |this| {
                this.child(div().text_color(muted).child("• not saved"))
                    .child(
                        Button::new("save")
                            .outline()
                            .xsmall()
                            .label("Save (Ctrl+S)")
                            .on_click(cx.listener(|this, _, _, cx| this.save(false, cx))),
                    )
            })
            .children(self.save_error.as_ref().map(|error| {
                div()
                    .text_color(theme::status_color(500, dark))
                    .child(format!("Not saved: {error}"))
            }))
            .when(conflict, |this| {
                this.child(
                    Button::new("overwrite")
                        .outline()
                        .xsmall()
                        .label("Overwrite file")
                        .on_click(cx.listener(|this, _, _, cx| this.save(true, cx))),
                )
                .child(
                    Button::new("reload")
                        .outline()
                        .xsmall()
                        .label("Discard my edits and reload")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(Reload))),
                )
            })
    }

    pub fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.exchange, Exchange::Sending(_)) {
            return;
        }
        let session = self.session.read(cx);
        let vars = variables(&self.doc, session.environment.as_ref());
        let client = session.client.clone();

        self.sent = None;
        let started = prepare_in(&self.doc, &vars, self.collection.as_deref())
            .map_err(|e| e.to_string())
            .and_then(|prepared| {
                let client = client.ok_or("the HTTP client could not be created")?;
                // A variable left in the address cannot be sent anywhere; say
                // so instead of showing the URL parser's complaint.
                let address = self.doc.url().unwrap_or_default();
                if let Some(name) = prepared
                    .unresolved
                    .iter()
                    .find(|name| address.contains(&format!("{{{{{name}}}}}")))
                {
                    return Err(format!(
                        "The URL uses {{{{{name}}}}}, which has no value. \
                         Choose an environment that defines it."
                    ));
                }
                let mut notices = prepared.warnings;
                if !prepared.unresolved.is_empty() {
                    let names: Vec<_> = prepared.unresolved.into_iter().collect();
                    notices.push(format!("unresolved variables: {}", names.join(", ")));
                }
                self.sent = Some(Sent {
                    summary: describe(&prepared.request),
                    notices,
                });
                runner::send(client, prepared.request)
            });

        self.exchange = match started {
            Err(error) => Exchange::Failed(error),
            Ok(in_flight) => Exchange::Sending(cx.spawn_in(window, async move |this, cx| {
                let result = in_flight.await;
                // Fails only if the window is gone.
                let _ = this.update_in(cx, |this, window, cx| this.finish(result, window, cx));
            })),
        };
        cx.notify();
    }

    fn finish(
        &mut self,
        result: Result<brusso_http::Response, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.exchange = match result {
            Err(error) => Exchange::Failed(error),
            Ok(received) => {
                let body = response::display_body(received.header("content-type"), &received.body);
                self.response_body.update(cx, |editor, cx| {
                    editor.set_highlighter(body.language, cx);
                    editor.set_value(body.text, window, cx);
                });
                Exchange::Done(Box::new(Received {
                    status: received.status,
                    status_text: received.status_text.clone(),
                    elapsed_ms: received.elapsed_ms(),
                    size: received.size(),
                    headers: received.headers,
                    note: body.note,
                }))
            }
        };
        cx.notify();
    }

    fn set_body_mode(&mut self, mode: &str, window: &mut Window, cx: &mut Context<Self>) {
        draft::set_body_mode(&mut self.doc, mode);
        let text = self.doc.body(mode).unwrap_or_default().to_string();
        let language = language_for(mode);
        self.body.update(cx, |editor, cx| {
            editor.set_highlighter(language, cx);
            editor.set_value(text, window, cx);
        });
        cx.notify();
    }

    fn url_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let method = self.doc.method().unwrap_or_else(|| "—".to_string());
        let color = theme::method_color(&method, cx.theme().is_dark());
        let sending = matches!(self.exchange, Exchange::Sending(_));
        let this = cx.entity();
        let selected = method.clone();

        h_flex()
            .gap_2()
            .px_3()
            .py_2()
            .items_center()
            .child(
                Button::new("method")
                    .outline()
                    .dropdown_caret(true)
                    .child(div().w(px(56.)).text_color(color).child(method))
                    .dropdown_menu(move |mut menu, _, _| {
                        for method in draft::METHODS {
                            let this = this.clone();
                            menu = menu.item(
                                PopupMenuItem::new(method)
                                    .checked(selected == method)
                                    .on_click(move |_, _, cx| {
                                        this.update(cx, |this, cx| {
                                            draft::set_method(&mut this.doc, method);
                                            cx.notify();
                                        })
                                    }),
                            );
                        }
                        menu
                    }),
            )
            .child(div().flex_1().min_w_0().child(Input::new(&self.url)))
            .child(if sending {
                Button::new("cancel")
                    .outline()
                    .label("Cancel")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.exchange = Exchange::Failed("request cancelled".to_string());
                        cx.notify();
                    }))
            } else {
                Button::new("send")
                    .primary()
                    .label("Send")
                    .disabled(self.doc.method().is_none())
                    .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)))
            })
    }

    /// A button that shows the current mode and offers `modes`.
    fn mode_menu(
        &self,
        id: &'static str,
        label: &str,
        current: String,
        modes: &'static [&'static str],
        apply: fn(&mut Self, &str, &mut Window, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let this = cx.entity();
        h_flex().pb_2().child(
            Button::new(id)
                .ghost()
                .small()
                .dropdown_caret(true)
                .label(format!("{label}: {current}"))
                .dropdown_menu(move |mut menu, _, _| {
                    for &mode in modes {
                        let this = this.clone();
                        menu =
                            menu.item(PopupMenuItem::new(mode).checked(current == mode).on_click(
                                move |_, window, cx| {
                                    this.update(cx, |this, cx| apply(this, mode, window, cx))
                                },
                            ));
                    }
                    menu
                }),
        )
    }

    /// Blocks Brusso shows but does not run yet.
    fn read_only_blocks(&self, names: &[&str], cx: &Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let mono = cx.theme().mono_font_family.clone();
        let blocks: Vec<(SharedString, String)> = self
            .doc
            .nodes
            .iter()
            .filter_map(|node| match &node.item {
                Item::Block(block) if names.contains(&block.name.as_str()) => {
                    let text = match &block.content {
                        Content::Text(text) => text.clone(),
                        Content::Dict(entries) => entries
                            .iter()
                            .map(|e| {
                                let off = if e.enabled { "" } else { "~" };
                                format!("{off}{}: {}", e.key, e.text())
                            })
                            .collect::<Vec<_>>()
                            .join("\n"),
                        Content::List(_) => String::new(),
                    };
                    Some((block.name.clone().into(), text))
                }
                _ => None,
            })
            .collect();

        v_flex()
            .gap_2()
            .child(
                div()
                    .text_color(muted)
                    .child("Read-only: Brusso does not run scripts, assertions or tests yet."),
            )
            .when(blocks.is_empty(), |this| {
                this.child(div().text_color(muted).child("Nothing in this request."))
            })
            .children(blocks.into_iter().map(|(name, text)| {
                v_flex()
                    .gap_1()
                    .child(div().text_color(muted).child(name))
                    .child(
                        v_flex()
                            .font_family(mono.clone())
                            .children(text.lines().map(|line| {
                                div()
                                    .min_h(px(18.))
                                    .child(SharedString::from(line.to_string()))
                            })),
                    )
            }))
            .into_any_element()
    }

    fn request_content(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let section = |title: &'static str| div().pt_2().pb_1().child(title);
        match self.request_tab {
            RequestTab::Params => v_flex()
                .child(section("Query"))
                .child(self.query.clone())
                .when(!self.doc.path_params().is_empty(), |this| {
                    this.child(section("Path")).child(self.path_params.clone())
                })
                .into_any_element(),
            RequestTab::Headers => self.headers.clone().into_any_element(),
            RequestTab::Vars => v_flex()
                .child(section("Pre-request variables"))
                .child(self.vars.clone())
                .child(
                    div()
                        .pt_3()
                        .child(self.read_only_blocks(&["vars:post-response"], cx)),
                )
                .into_any_element(),
            RequestTab::Body => {
                let mode = self.doc.body_mode().to_string();
                let supported = draft::BODY_MODES.contains(&mode.as_str());
                v_flex()
                    .size_full()
                    .child(self.mode_menu(
                        "body-mode",
                        "Body",
                        mode.clone(),
                        &draft::BODY_MODES,
                        |this, mode, window, cx| this.set_body_mode(mode, window, cx),
                        cx,
                    ))
                    .child(if mode == "none" {
                        div().text_color(muted).child("No body").into_any_element()
                    } else if mode == draft::MULTIPART {
                        div()
                            .id("multipart-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(self.multipart.clone())
                            .into_any_element()
                    } else if !supported {
                        div()
                            .text_color(muted)
                            .child(format!("Body mode `{mode}` is not supported yet."))
                            .into_any_element()
                    } else {
                        div()
                            .flex_1()
                            .min_h_0()
                            .child(Editor::new(&self.body).h_full())
                            .into_any_element()
                    })
                    .into_any_element()
            }
            RequestTab::Auth => {
                let mode = self.doc.auth_mode().to_string();
                let fields = self
                    .auth
                    .iter()
                    .filter(|field| field.mode == mode)
                    .map(|field| {
                        let secret = field.key == "password" || field.mode == "bearer";
                        v_flex().gap_1().pb_2().child(field.label).child(
                            Input::new(&field.state)
                                .small()
                                .when(secret, |input| input.mask_toggle()),
                        )
                    })
                    .collect::<Vec<_>>();
                let hint = match mode.as_str() {
                    "none" => Some("No authentication".to_string()),
                    "inherit" => Some(
                        "Folder and collection auth are not loaded yet; the request is sent \
                         without it."
                            .to_string(),
                    ),
                    "basic" | "bearer" | "apikey" => None,
                    other => Some(format!("Auth mode `{other}` is not supported yet.")),
                };
                let placement = (mode == "apikey").then(|| {
                    let current = self
                        .doc
                        .get("auth:apikey", "placement")
                        .unwrap_or("header")
                        .to_string();
                    self.mode_menu(
                        "placement",
                        "Add to",
                        current,
                        &["header", "queryparams"],
                        |this, placement, _, cx| {
                            draft::set_field(&mut this.doc, "auth:apikey", "placement", placement);
                            cx.notify();
                        },
                        cx,
                    )
                });
                v_flex()
                    .child(self.mode_menu(
                        "auth-mode",
                        "Auth",
                        mode.clone(),
                        &draft::AUTH_MODES,
                        |this, mode, _, cx| {
                            draft::set_auth_mode(&mut this.doc, mode);
                            cx.notify();
                        },
                        cx,
                    ))
                    .children(hint.map(|hint| div().text_color(muted).child(hint)))
                    .children(fields)
                    .children(placement)
                    .into_any_element()
            }
            RequestTab::Script => {
                self.read_only_blocks(&["script:pre-request", "script:post-response"], cx)
            }
            RequestTab::Assert => self.read_only_blocks(&["assert"], cx),
            RequestTab::Tests => self.read_only_blocks(&["tests"], cx),
        }
    }

    fn request_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = REQUEST_TABS
            .iter()
            .position(|(tab, _)| *tab == self.request_tab)
            .unwrap_or(0);
        // The editor scrolls itself; everything else scrolls here.
        let editor = self.request_tab == RequestTab::Body;
        v_flex()
            .size_full()
            .child(
                TabBar::new("request-tabs")
                    .px_2()
                    .underline()
                    .small()
                    .selected_index(selected)
                    .on_click(cx.listener(|this, index: &usize, _, cx| {
                        if let Some(&(tab, _)) = REQUEST_TABS.get(*index) {
                            this.request_tab = tab;
                            cx.notify();
                        }
                    }))
                    .children(
                        REQUEST_TABS
                            .iter()
                            .map(|(_, label)| Tab::new().label(*label)),
                    ),
            )
            .child(
                div()
                    .id("request-content")
                    .flex_1()
                    .min_h_0()
                    .p_3()
                    .when(!editor, |this| this.overflow_y_scroll())
                    .child(self.request_content(cx)),
            )
    }

    fn response_pane(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let dark = cx.theme().is_dark();
        let pane = v_flex().size_full();
        let message = |text: String, color| {
            div()
                .p_3()
                .text_color(color)
                .child(SharedString::from(text))
        };
        let received = match &self.exchange {
            Exchange::Idle => {
                return pane.child(message("Press Send to see the response.".into(), muted))
            }
            Exchange::Sending(_) => return pane.child(message("Sending…".into(), muted)),
            Exchange::Failed(error) => {
                let notices = self.sent.iter().flat_map(|s| s.notices.clone());
                return pane
                    .child(message(error.clone(), theme::status_color(500, dark)))
                    .children(notices.map(|n| message(n, muted)));
            }
            Exchange::Done(received) => received,
        };

        let selected = RESPONSE_TABS
            .iter()
            .position(|(tab, _)| *tab == self.response_tab)
            .unwrap_or(0);
        let status = h_flex()
            .gap_3()
            .px_3()
            .items_center()
            .child(
                div()
                    .text_color(theme::status_color(received.status, dark))
                    .child(format!("{} {}", received.status, received.status_text)),
            )
            .child(div().child(format!("{} ms", received.elapsed_ms)))
            .child(div().child(response::format_size(received.size)));

        let tabs = TabBar::new("response-tabs")
            .px_2()
            .underline()
            .small()
            .selected_index(selected)
            .on_click(cx.listener(|this, index: &usize, _, cx| {
                if let Some(&(tab, _)) = RESPONSE_TABS.get(*index) {
                    this.response_tab = tab;
                    cx.notify();
                }
            }))
            .children(
                RESPONSE_TABS
                    .iter()
                    .map(|(_, label)| Tab::new().label(*label)),
            );

        let mono = cx.theme().mono_font_family.clone();
        let content = match self.response_tab {
            ResponseTab::Response => v_flex()
                .size_full()
                .children(
                    received
                        .note
                        .clone()
                        .map(|note| div().pb_1().text_color(muted).child(note)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(Editor::new(&self.response_body).readonly(true).h_full()),
                )
                .into_any_element(),
            ResponseTab::Headers => v_flex()
                .children(received.headers.iter().map(|(name, value)| {
                    h_flex()
                        .gap_2()
                        .py_0p5()
                        .items_start()
                        .child(div().w(px(180.)).flex_shrink_0().child(name.clone()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(muted)
                                .child(value.clone()),
                        )
                }))
                .into_any_element(),
            ResponseTab::Timeline => {
                let summary = self.sent.as_ref().map(|s| s.summary.as_str());
                let notices = self.sent.iter().flat_map(|s| s.notices.clone());
                v_flex()
                    .gap_2()
                    .children(notices.map(|n| div().text_color(muted).child(n)))
                    .child(v_flex().font_family(mono).children(
                        summary.unwrap_or_default().lines().map(|line| {
                            div()
                                .min_h(px(18.))
                                .child(SharedString::from(line.to_string()))
                        }),
                    ))
                    .into_any_element()
            }
            ResponseTab::Tests => div()
                .text_color(muted)
                .child("Tests are not run yet.")
                .into_any_element(),
        };
        let editor = self.response_tab == ResponseTab::Response;

        pane.child(h_flex().justify_between().child(tabs).child(status))
            .child(
                div()
                    .id("response-content")
                    .flex_1()
                    .min_h_0()
                    .p_3()
                    .when(!editor, |this| this.overflow_y_scroll())
                    .child(content),
            )
    }
}

/// The request as it went out. Secrets typed into auth fields are masked.
fn describe(request: &Request) -> String {
    let mut out = format!("> {} {}\n", request.method, request.url);
    for (name, value) in &request.headers {
        let value = if name.eq_ignore_ascii_case("authorization") {
            "••••••"
        } else {
            value
        };
        out.push_str(&format!("> {name}: {value}\n"));
    }
    match &request.body {
        Some(Body::Bytes(bytes)) => {
            out.push('\n');
            let body = response::display_body(None, bytes);
            out.extend(body.text.chars().take(4000));
        }
        Some(Body::Multipart { parts, .. }) => {
            out.push('\n');
            let lines = parts.iter().map(|part| match &part.data {
                PartData::Text(text) => format!("{}: {text}\n", part.name),
                PartData::File(path) => format!("{}: @file({})\n", part.name, path.display()),
            });
            out.extend(lines.collect::<String>().chars().take(4000));
        }
        None => {}
    }
    out
}

impl Render for RequestPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let border = cx.theme().border;
        let name = self.name();

        v_flex()
            .size_full()
            .child(self.title_bar(name, cx))
            .child(self.url_bar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .border_t_1()
                    .border_color(border)
                    .child(
                        h_resizable("split")
                            .child(resizable_panel().child(self.request_pane(cx)))
                            .child(resizable_panel().child(self.response_pane(cx))),
                    ),
            )
    }
}
