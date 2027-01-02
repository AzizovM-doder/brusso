//! One open tab of a request: URL bar, request pane and response pane. The
//! same view, without the URL and the response, edits `folder.bru` and
//! `collection.bru`.

use std::path::{Path, PathBuf};

use brusso_bru::{Document, Item, KeyValue};
use brusso_run::{
    ai::{describe as ai_describe, Kind as AiKind},
    collection::{self, Collection},
    config::HistoryEntry,
    edit,
    examples::{self, Example},
    graphql::{self, Schema},
    report::ReportOptions,
    Outcome,
};
use std::{sync::Arc, time::Instant};

use gpui::{
    div, img, prelude::FluentBuilder as _, AnyElement, App, AppContext as _, ClipboardItem,
    Context, Entity, EventEmitter, Image, ImageFormat, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex, h_resizable,
    input::{Editor, EditorState, Input, InputEvent, InputState, TextDecorationCollection},
    menu::DropdownMenu as _,
    resizable_panel,
    text::TextView,
    v_flex, v_resizable, ActiveTheme as _, Disableable as _, Sizable as _,
};
use gpui_kit_assets::IconName;

use brusso_http::{Response, StreamEvent};

mod complete;
mod socket;

use super::icons::icon;
use super::{
    ai,
    auth::{self, Kind},
    bruno, code, dialogs,
    multipart::MultipartEditor,
    rows::{RowsChanged, RowsEditor},
    schema,
    session::Session,
    theme::{self, r},
    tools,
    vars::Known,
};
use crate::{
    draft,
    response::{self, Format},
    runner, save,
};

/// What kind of file is being edited.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Request,
    Folder,
    Collection,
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
    Docs,
    Settings,
}

const REQUEST_TABS: &[(RequestTab, &str)] = &[
    (RequestTab::Params, "Params"),
    (RequestTab::Body, "Body"),
    (RequestTab::Headers, "Headers"),
    (RequestTab::Auth, "Auth"),
    (RequestTab::Vars, "Vars"),
    (RequestTab::Script, "Script"),
    (RequestTab::Assert, "Assert"),
    (RequestTab::Tests, "Tests"),
    (RequestTab::Docs, "Docs"),
    (RequestTab::Settings, "Settings"),
];

const SETTINGS_TABS: &[(RequestTab, &str)] = &[
    (RequestTab::Headers, "Headers"),
    (RequestTab::Auth, "Auth"),
    (RequestTab::Vars, "Vars"),
    (RequestTab::Script, "Script"),
    (RequestTab::Tests, "Tests"),
    (RequestTab::Docs, "Docs"),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResponseTab {
    Response,
    Headers,
    Timeline,
    Tests,
}

const RESPONSE_TABS: [ResponseTab; 4] = [
    ResponseTab::Response,
    ResponseTab::Headers,
    ResponseTab::Timeline,
    ResponseTab::Tests,
];

enum Exchange {
    Idle,
    /// Dropping the task cancels the request.
    Sending(#[allow(dead_code)] Task<()>),
    Done(Box<Done>),
}

struct Done {
    outcome: Outcome,
    note: Option<String>,
}

/// An event stream that is still open.
struct Live {
    status: u16,
    status_text: String,
    headers: Vec<(String, String)>,
    url: String,
    body: Vec<u8>,
    started: Instant,
}

/// How much of an open stream the editor shows.
const LIVE_SHOWN: usize = 200 * 1024;

/// The user wants the file read from disk again, dropping the edits.
pub struct Reload;

pub struct RequestPanel {
    session: Entity<Session>,
    kind: FileKind,
    path: PathBuf,
    /// The folder of the collection the file is part of.
    owner: Option<PathBuf>,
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
    response_vars: Entity<RowsEditor>,
    assertions: Entity<RowsEditor>,
    form: Entity<RowsEditor>,
    multipart: Entity<MultipartEditor>,
    body: Entity<EditorState>,
    graphql: Entity<EditorState>,
    graphql_vars: Entity<EditorState>,
    pre_script: Entity<EditorState>,
    post_script: Entity<EditorState>,
    tests: Entity<EditorState>,
    docs: Entity<EditorState>,
    file_path: Entity<InputState>,
    file_type: Entity<InputState>,
    max_redirects: Entity<InputState>,
    timeout: Entity<InputState>,
    /// One per entry of [`auth::FIELDS`]; `None` for menus and checkboxes.
    auth: Vec<Option<Entity<InputState>>>,

    request_tab: RequestTab,
    response_tab: ResponseTab,
    exchange: Exchange,
    live: Option<Live>,
    /// The schema of a GraphQL server, by the address it was read from.
    schema: Option<(String, std::rc::Rc<Schema>)>,
    /// Completion in the query editor, which the schema is handed to.
    completion: complete::GraphqlCompletion,
    /// Set while the schema is being asked for.
    schema_loading: Option<Task<()>>,
    /// Set for a WebSocket request, which has its own form.
    socket: Option<socket::Socket>,
    response_body: Entity<EditorState>,
    /// How the response body is written, and whether it is drawn instead.
    format: Format,
    preview: bool,
    /// The content type the format was chosen for.
    content_type: Option<String>,
    /// The response image, kept so it is decoded once.
    preview_image: Option<Arc<Image>>,
    /// What copying or saving the response had to say.
    response_message: Option<String>,

    known: Known,
    variables_key: Option<VariablesKey>,
    sent: u64,
    /// The colours of `{{…}}` in each body editor.
    marks: Vec<(Entity<EditorState>, TextDecorationCollection)>,

    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Reload> for RequestPanel {}

/// A variable was written into an environment.
pub struct VariablesChanged;

impl EventEmitter<VariablesChanged> for RequestPanel {}

/// What the list of variables was made from.
#[derive(PartialEq)]
struct VariablesKey {
    doc: Document,
    environment: Option<brusso_bru::Environment>,
    name: Option<String>,
    global: Vec<(String, String)>,
    /// Grows when a request was sent, because scripts set variables.
    sent: u64,
}

fn language_for(mode: &str) -> &'static str {
    match mode {
        "json" => "json",
        "xml" => "html",
        _ => "text",
    }
}

/// The body modes edited as one free text.
fn is_text_mode(mode: &str) -> bool {
    matches!(mode, "json" | "text" | "xml" | "sparql")
}

/// An input whose changes are written into the document.
fn input(
    value: String,
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut Context<RequestPanel>,
    subscriptions: &mut Vec<Subscription>,
    apply: impl Fn(&mut Document, &str) + 'static,
) -> Entity<InputState> {
    let state = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
    });
    subscriptions.push(
        cx.subscribe(&state, move |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let value = state.read(cx).value();
                apply(&mut this.doc, &value);
                cx.notify();
            }
        }),
    );
    state
}

/// A code editor whose changes are written into the document.
fn editor(
    value: String,
    language: &'static str,
    window: &mut Window,
    cx: &mut Context<RequestPanel>,
    subscriptions: &mut Vec<Subscription>,
    apply: impl Fn(&mut Document, &str) + 'static,
) -> Entity<EditorState> {
    let state = cx.new(|cx| {
        EditorState::new(window, cx)
            .language(language)
            .default_value(value)
    });
    subscriptions.push(
        cx.subscribe(&state, move |this, state, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let value = state.read(cx).value();
                apply(&mut this.doc, &value);
                cx.notify();
            }
        }),
    );
    state
}

/// A name/value table bound to a dictionary block.
fn table(
    id: &'static str,
    block: &'static str,
    fixed: bool,
    rows: Vec<KeyValue>,
    window: &mut Window,
    cx: &mut Context<RequestPanel>,
    subscriptions: &mut Vec<Subscription>,
) -> Entity<RowsEditor> {
    let editor = cx.new(|cx| {
        let editor = RowsEditor::new(id, fixed, &rows, window, cx).described();
        match block {
            "vars:post-response" => editor.value_label("Expr"),
            "assert" => editor.assertion(&rows, window, cx),
            _ => editor,
        }
    });
    subscriptions.push(
        cx.subscribe(&editor, move |this, editor, _: &RowsChanged, cx| {
            let rows = editor.read(cx).values(cx);
            draft::set_rows(&mut this.doc, block, &rows);
            cx.notify();
        }),
    );
    editor
}

impl RequestPanel {
    pub fn new(
        session: Entity<Session>,
        kind: FileKind,
        path: PathBuf,
        source: String,
        doc: Document,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut subs = Vec::new();
        let subs = &mut subs;
        let owner = path
            .ancestors()
            .skip(1)
            .find(|folder| brusso_run::discover::is_collection(folder))
            .map(Path::to_path_buf)
            .or_else(|| session.read(cx).root.clone());
        let collection = owner.clone();
        let text = |block: &str| doc.text_block(block).unwrap_or_default().to_string();

        let websocket = brusso_run::protocols::is_websocket(&doc);
        let url_value = if brusso_run::protocols::block(&doc).is_some() {
            brusso_run::protocols::url(&doc).to_string()
        } else {
            doc.url().unwrap_or_default().to_string()
        };
        let url = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("https://")
                .default_value(url_value)
        });
        subs.push(
            cx.subscribe_in(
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
            ),
        );

        let query = cx
            .new(|cx| RowsEditor::new("query", false, &doc.query_params(), window, cx).described());
        subs.push(cx.subscribe_in(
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
        let rows = |block: &str| doc.key_values(block);
        let path_params = table(
            "path",
            "params:path",
            true,
            doc.path_params(),
            window,
            cx,
            subs,
        );
        // gRPC calls its headers metadata.
        let headers_block = if brusso_run::protocols::is_grpc(&doc) {
            "metadata"
        } else {
            "headers"
        };
        let headers = table(
            "headers",
            headers_block,
            false,
            doc.key_values(headers_block),
            window,
            cx,
            subs,
        );
        let vars = table(
            "vars",
            "vars:pre-request",
            false,
            rows("vars:pre-request"),
            window,
            cx,
            subs,
        );
        let response_vars = table(
            "response-vars",
            "vars:post-response",
            false,
            rows("vars:post-response"),
            window,
            cx,
            subs,
        );
        let assertions = table("assert", "assert", false, rows("assert"), window, cx, subs);
        let form = table(
            "form",
            "body:form-urlencoded",
            false,
            rows("body:form-urlencoded"),
            window,
            cx,
            subs,
        );

        let mode = doc.body_mode().to_string();
        let body_value = doc.body(&mode).unwrap_or_default().to_string();
        let body = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language_for(&mode))
                .default_value(body_value)
        });
        subs.push(cx.subscribe(&body, |this, body, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let mode = this.doc.body_mode().to_string();
                if is_text_mode(&mode) {
                    let text = body.read(cx).value();
                    draft::set_body(&mut this.doc, &mode, &text);
                    cx.notify();
                }
            }
        }));

        let multipart =
            cx.new(|cx| MultipartEditor::new(collection, draft::multipart_rows(&doc), window, cx));
        subs.push(
            cx.subscribe(&multipart, |this, editor, _: &RowsChanged, cx| {
                let rows = editor.read(cx).values(cx);
                draft::set_multipart(&mut this.doc, &rows);
                cx.notify();
            }),
        );

        let graphql = editor(
            text("body:graphql"),
            "graphql",
            window,
            cx,
            subs,
            |doc, t| draft::set_text(doc, "body:graphql", t),
        );
        let graphql_vars = editor(
            text("body:graphql:vars"),
            "json",
            window,
            cx,
            subs,
            |doc, t| draft::set_text(doc, "body:graphql:vars", t),
        );
        let pre_script = editor(
            text("script:pre-request"),
            "javascript",
            window,
            cx,
            subs,
            |doc, t| draft::set_text(doc, "script:pre-request", t),
        );
        let post_script = editor(
            text("script:post-response"),
            "javascript",
            window,
            cx,
            subs,
            |doc, t| draft::set_text(doc, "script:post-response", t),
        );
        let tests = editor(text("tests"), "javascript", window, cx, subs, |doc, t| {
            draft::set_text(doc, "tests", t)
        });
        let docs = editor(text("docs"), "text", window, cx, subs, |doc, t| {
            draft::set_text(doc, "docs", t)
        });

        let (file, content_type) = doc.body_file().unwrap_or_default();
        let file_path = input(file, "File path", window, cx, subs, |doc, path| {
            let kind = doc.body_file().and_then(|(_, t)| t).unwrap_or_default();
            draft::set_body_file(doc, path, &kind);
        });
        let file_type = input(
            content_type.unwrap_or_default(),
            "application/octet-stream",
            window,
            cx,
            subs,
            |doc, kind| {
                let path = doc.body_file().map(|(p, _)| p).unwrap_or_default();
                draft::set_body_file(doc, &path, kind.trim());
            },
        );

        let setting = |key: &str| doc.get("settings", key).unwrap_or_default().to_string();
        let number = |key: &'static str| {
            move |doc: &mut Document, value: &str| {
                let value = value.trim();
                if value.is_empty() {
                    draft::remove_field(doc, "settings", key);
                } else if value.parse::<u64>().is_ok() {
                    draft::set_field(doc, "settings", key, value);
                }
            }
        };
        let max_redirects = input(
            setting("maxRedirects"),
            "5",
            window,
            cx,
            subs,
            number("maxRedirects"),
        );
        let timeout = input(
            setting("timeout"),
            "No limit",
            window,
            cx,
            subs,
            number("timeout"),
        );

        let auth = auth::FIELDS
            .iter()
            .map(|field| {
                let secret = matches!(field.kind, Kind::Secret);
                if !matches!(field.kind, Kind::Text | Kind::Secret) {
                    return None;
                }
                let block = format!("auth:{}", field.mode);
                let value = doc
                    .get(&block, field.key)
                    .unwrap_or(field.default)
                    .to_string();
                let state = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(field.label)
                        .masked(secret)
                        .default_value(value)
                });
                let key = field.key;
                subs.push(
                    cx.subscribe(&state, move |this, state, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            let value = state.read(cx).value();
                            draft::set_field(&mut this.doc, &block, key, &value);
                            cx.notify();
                        }
                    }),
                );
                Some(state)
            })
            .collect();

        let response_body = cx.new(|cx| EditorState::new(window, cx).language("text"));
        let known = Known::default();
        let marks = [&body, &graphql, &graphql_vars]
            .map(|editor| {
                let marks = editor.update(cx, |state, cx| {
                    known.attach(state, cx);
                    state.create_decorations_collection(Vec::new(), cx)
                });
                (editor.clone(), marks)
            })
            .into();
        let completion = complete::GraphqlCompletion {
            variables: known.clone(),
            ..Default::default()
        };
        graphql.update(cx, |state, _| {
            state.lsp_mut().completion_provider = Some(std::rc::Rc::new(completion.clone()));
        });
        for (editor, kind) in [
            (&pre_script, AiKind::PreRequest),
            (&post_script, AiKind::PostResponse),
            (&tests, AiKind::Tests),
        ] {
            let suggestion = complete::ScriptSuggestion {
                kind,
                panel: cx.entity().downgrade(),
                session: session.clone(),
                variables: known.clone(),
            };
            editor.update(cx, |state, _| {
                state.lsp_mut().completion_provider = Some(std::rc::Rc::new(suggestion));
            });
        }
        // Another environment changes what the names stand for.
        subs.push(cx.observe(&session, |_, _, cx| cx.notify()));
        let grpc = brusso_run::protocols::is_grpc(&doc);
        let socket = ((websocket || grpc) && kind == FileKind::Request)
            .then(|| socket::Socket::new(&doc, window, cx, subs));
        let request_tab = match kind {
            FileKind::Request if websocket || grpc => RequestTab::Body,
            FileKind::Request if mode == "none" => RequestTab::Params,
            FileKind::Request => RequestTab::Body,
            _ => RequestTab::Headers,
        };
        let subscriptions = std::mem::take(subs);

        RequestPanel {
            session,
            kind,
            path,
            owner,
            original: doc.clone(),
            doc,
            source,
            save_error: None,
            url,
            query,
            path_params,
            headers,
            vars,
            response_vars,
            assertions,
            form,
            multipart,
            body,
            graphql,
            graphql_vars,
            pre_script,
            post_script,
            tests,
            docs,
            file_path,
            file_type,
            max_redirects,
            timeout,
            auth,
            request_tab,
            response_tab: ResponseTab::Response,
            exchange: Exchange::Idle,
            live: None,
            socket,
            schema: None,
            completion,
            schema_loading: None,
            response_body,
            format: Format::Raw,
            preview: false,
            content_type: None,
            preview_image: None,
            response_message: None,
            known,
            variables_key: None,
            sent: 0,
            marks,
            _subscriptions: subscriptions,
        }
    }

    /// Whether the file differs from what is on screen.
    pub fn is_edited(&self) -> bool {
        self.doc != self.original
    }

    /// What the tab writes before the name: the method, or "GQL".
    pub(super) fn tab_method(&self) -> Option<String> {
        if self.doc.get("meta", "type") == Some("graphql") {
            return Some("GQL".to_string());
        }
        self.method()
    }

    pub fn method(&self) -> Option<String> {
        self.doc.method()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn kind(&self) -> FileKind {
        self.kind
    }

    /// The label of the tab.
    pub fn name(&self) -> String {
        let folder = |path: &Path| {
            path.parent()
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        match (self.kind, self.doc.name()) {
            (FileKind::Collection, _) => "Collection settings".to_string(),
            (FileKind::Folder, name) => {
                let name = name.map_or_else(|| folder(&self.path), str::to_string);
                format!("{name} (folder)")
            }
            (FileKind::Request, Some(name)) => name.to_string(),
            (FileKind::Request, None) => self
                .path
                .file_stem()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        }
    }

    /// Writes the edits to the file. `overwrite` also replaces a file that
    /// changed on disk meanwhile.
    pub fn save(&mut self, overwrite: bool, cx: &mut Context<Self>) {
        // An untouched file is never written, whatever is on disk now.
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

    /// Why the file could not be saved, and, for folder and collection
    /// settings that have no URL bar, their name.
    fn title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let dark = cx.theme().is_dark();
        let conflict = self.save_error.as_ref().is_some_and(|e| e.can_overwrite());
        let named = self.kind != FileKind::Request;
        h_flex()
            .px(r(16.))
            .gap(r(8.))
            .items_center()
            .when(named || self.save_error.is_some(), |this| this.pt(r(8.)))
            .when(named, |this| this.child(self.name()))
            .when(named && self.is_edited(), |this| {
                this.child(div().text_color(muted).child("• not saved"))
                    .child(
                        Button::new("save-settings")
                            .outline()
                            .xsmall()
                            .label(crate::ui::keys("Save (Ctrl+S)"))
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
        if self.socket.is_some() {
            return self.socket_go(window, cx);
        }
        if self.kind != FileKind::Request || matches!(self.exchange, Exchange::Sending(_)) {
            return;
        }
        let context = self.session.read(cx).context();
        let questions = match &context {
            Ok(context) => context.prompts_of(&self.path, &self.doc),
            Err(_) => Vec::new(),
        };
        if questions.is_empty() {
            return self.start(context, window, cx);
        }
        let this = cx.entity();
        dialogs::questions("Values for this request", questions, "Send", window, cx, {
            move |answers, window, cx| {
                let context = context.clone();
                this.update(cx, |this, cx| {
                    let context = context.map(|mut context| {
                        context.prompts = answers
                            .into_iter()
                            .map(|(name, value)| (format!("?{name}"), value))
                            .collect();
                        context
                    });
                    this.start(context, window, cx);
                })
            }
        });
    }

    fn start(
        &mut self,
        context: Result<brusso_run::Context, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (path, doc) = (self.path.clone(), self.doc.clone());
        let (sender, mut events) = tokio::sync::mpsc::unbounded_channel();
        let started = context.and_then(|mut context| {
            context.stream = Some(Arc::new(move |event| {
                // Nobody listens any more once the request is cancelled.
                let _ = sender.send(event);
            }));
            runner::spawn(async move { context.execute(&path, &doc).await })
        });
        self.live = None;
        match started {
            Err(error) => {
                let outcome = Outcome {
                    error: Some(error),
                    ..Outcome::default()
                };
                self.finish(outcome, window, cx);
            }
            Ok(in_flight) => {
                self.exchange = Exchange::Sending(cx.spawn_in(window, async move |this, cx| {
                    // Ends when the request does: the sender goes with it.
                    while let Some(event) = events.recv().await {
                        let mut batch = vec![event];
                        while let Ok(more) = events.try_recv() {
                            batch.push(more);
                        }
                        let shown =
                            this.update_in(cx, |this, window, cx| this.streamed(batch, window, cx));
                        if shown.is_err() {
                            return;
                        }
                    }
                    let outcome = in_flight.await.unwrap_or_else(|error| Outcome {
                        error: Some(error),
                        ..Outcome::default()
                    });
                    // Fails only if the window is gone.
                    let _ = this.update_in(cx, |this, window, cx| this.finish(outcome, window, cx));
                }));
            }
        }
        cx.notify();
    }

    /// Shows what an open event stream has sent.
    fn streamed(&mut self, events: Vec<StreamEvent>, window: &mut Window, cx: &mut Context<Self>) {
        for event in events {
            match event {
                StreamEvent::Opened {
                    status,
                    status_text,
                    headers,
                    url,
                } => {
                    self.live = Some(Live {
                        status,
                        status_text,
                        headers,
                        url,
                        body: Vec::new(),
                        started: Instant::now(),
                    });
                    self.response_body.update(cx, |editor, cx| {
                        // So that following the end keeps the view full.
                        editor.set_scroll_beyond_last_line(Some(0), window, cx);
                        editor.set_highlighter("text", cx);
                        editor.set_value("", window, cx);
                    });
                }
                StreamEvent::Data(data) => {
                    if let Some(live) = &mut self.live {
                        live.body.extend(data);
                        // The oldest part goes when a stream runs for long.
                        if live.body.len() > 4 * LIVE_SHOWN {
                            live.body.drain(..live.body.len() - 2 * LIVE_SHOWN);
                        }
                    }
                }
            }
        }
        if let Some(live) = &self.live {
            let tail = &live.body[live.body.len().saturating_sub(LIVE_SHOWN)..];
            let text = String::from_utf8_lossy(tail).into_owned();
            self.response_body.update(cx, |editor, cx| {
                editor.set_value(text, window, cx);
                // The newest events stay in view.
                editor.set_scroll_y_f64(-1e12, cx);
            });
        }
        cx.notify();
    }

    /// Stops the request. What a stream had sent stays as the response.
    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let outcome = match self.live.take() {
            Some(live) => Outcome {
                response: Some(Response {
                    status: live.status,
                    status_text: live.status_text,
                    headers: live.headers,
                    body: live.body,
                    elapsed: live.started.elapsed(),
                    url: live.url,
                    sent_headers: Vec::new(),
                    redirects: Vec::new(),
                }),
                warnings: vec!["Stopped here: the server had not ended the stream.".into()],
                ..Outcome::default()
            },
            None => Outcome {
                error: Some("request cancelled".to_string()),
                ..Outcome::default()
            },
        };
        // Replacing the exchange drops the task, which ends the request.
        self.finish(outcome, window, cx);
    }

    /// Reads the variables again when the request, the environment or what
    /// scripts set has changed, and colours the names.
    fn sync_variables(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        let key = VariablesKey {
            doc: self.doc.clone(),
            environment: session.environment.clone(),
            name: session.env_name.clone(),
            global: session.global().map(|g| g.values()).unwrap_or_default(),
            sent: self.sent,
        };
        if self.variables_key.as_ref() == Some(&key) {
            return;
        }
        if let Ok(context) = session.context() {
            *self.known.0.borrow_mut() = context.variable_list(&self.path, &self.doc);
        }
        self.variables_key = Some(key);
        let dark = cx.theme().is_dark();
        let (known, missing) = (
            theme::variable_color(true, dark),
            theme::variable_color(false, dark),
        );
        let text = self.url.read(cx).value();
        let decorations = self.known.decorations(&text, known, missing);
        self.url
            .update(cx, |input, cx| input.set_decorations(decorations, cx));
        for (editor, marks) in &self.marks {
            let text = editor.read(cx).value();
            marks.set(self.known.decorations(&text, known, missing), cx);
        }
        let _ = window;
    }

    /// Writes `name` into the chosen environment.
    fn set_variable(&mut self, name: String, value: String, cx: &mut Context<Self>) {
        let result = (|| {
            let session = self.session.read(cx);
            let (Some(root), Some(env)) = (session.root.clone(), session.env_name.clone()) else {
                return Err("Choose or create an environment first.".to_string());
            };
            let collection = Collection::open(&root).map_err(|e| e.to_string())?;
            let file = collection
                .environments
                .iter()
                .find(|e| e.name == env)
                .ok_or("The environment file is gone.")?;
            let mut variables = file.environment.variables.clone();
            let secrets = file.environment.secrets.clone();
            let secret = secrets.iter().any(|s| s.name == name);
            if !secret {
                match variables.iter_mut().find(|v| v.name == name) {
                    Some(found) => {
                        found.value = value.clone();
                        found.enabled = true;
                    }
                    None => variables.push(KeyValue {
                        name: name.clone(),
                        value: value.clone(),
                        enabled: true,
                        description: String::new(),
                    }),
                }
                edit::save_environment(&root, &env, &variables, &secrets)
                    .map_err(|e| e.to_string())?;
            }
            Ok((root, env, secret))
        })();
        match result {
            Err(error) => self.response_message = Some(error),
            Ok((root, env, secret)) => {
                if secret {
                    let stored = self.session.update(cx, |session, _| {
                        session
                            .secrets
                            .entry(root)
                            .or_default()
                            .entry(env.clone())
                            .or_default()
                            .insert(name.clone(), value);
                        session.store.save_secrets(&session.secrets)
                    });
                    if let Err(error) = stored {
                        self.response_message = Some(format!("Not saved: {error}"));
                        cx.notify();
                        return;
                    }
                }
                self.response_message = Some(format!("`{name}` saved in {env}."));
                self.sent += 1;
                cx.emit(VariablesChanged);
            }
        }
        cx.notify();
    }

    fn selection_to_variable(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.response_body.read(cx).selected_value().to_string();
        if value.is_empty() {
            self.response_message = Some("Select text in the response first.".to_string());
            cx.notify();
            return;
        }
        // A quoted JSON string is its content.
        let value = serde_json::from_str::<String>(&value).unwrap_or(value);
        let this = cx.entity();
        dialogs::prompt(
            "Save selection as variable",
            String::new(),
            "Save",
            window,
            cx,
            move |name, _, cx| {
                let value = value.clone();
                this.update(cx, |this, cx| this.set_variable(name, value, cx));
            },
        );
    }

    /// Reads the file again after its examples changed. There are no edits to
    /// lose: both actions that lead here ask for a saved request first.
    fn read_again(&mut self, cx: &mut Context<Self>) {
        let read = std::fs::read_to_string(&self.path)
            .map_err(|e| e.to_string())
            .and_then(|source| Ok((collection::read_document(&self.path)?, source)));
        match read {
            Ok((doc, source)) => {
                self.original = doc.clone();
                self.doc = doc;
                self.source = source;
            }
            Err(error) => self.response_message = Some(error),
        }
        cx.notify();
    }

    fn save_example(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let problem = |this: &mut Self, text: &str, cx: &mut Context<Self>| {
            this.response_message = Some(text.to_string());
            cx.notify();
        };
        if self.is_edited() {
            return problem(
                self,
                &crate::ui::keys("Save the request first (Ctrl+S)."),
                cx,
            );
        }
        let Some(received) = self.received().and_then(|o| o.response.as_ref()) else {
            return;
        };
        if received.body.len() > 1_000_000 {
            return problem(
                self,
                "Too large to keep in the request file (over 1 MB).",
                cx,
            );
        }
        if std::str::from_utf8(&received.body).is_err() {
            return problem(self, "Only a text response can be an example.", cx);
        }
        let content_type = received.header("content-type").unwrap_or_default();
        let example = Example {
            name: String::new(),
            method: self.doc.method().unwrap_or_default(),
            url: self.doc.url().unwrap_or_default().to_string(),
            status: received.status,
            status_text: received.status_text.clone(),
            headers: received.headers.clone(),
            body_type: Example::body_type_of(content_type).to_string(),
            body: response::display_body(Some(content_type), &received.body).text,
        };
        let this = cx.entity();
        dialogs::prompt(
            "Save response as example",
            format!("{} {}", example.status, example.status_text),
            "Save",
            window,
            cx,
            move |name, _, cx| {
                let example = Example {
                    name,
                    ..example.clone()
                };
                this.update(cx, |this, cx| {
                    match examples::add(&this.path, &example) {
                        Ok(()) => {
                            this.read_again(cx);
                            this.response_message =
                                Some(format!("Example “{}” saved.", example.name));
                        }
                        Err(error) => this.response_message = Some(format!("Not saved: {error}")),
                    }
                    cx.notify();
                });
            },
        );
    }

    pub(super) fn show_examples(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_edited() {
            self.response_message = Some(crate::ui::keys("Save the request first (Ctrl+S)."));
            cx.notify();
            return;
        }
        let this = cx.entity();
        tools::examples(
            self.path.clone(),
            std::rc::Rc::new(move |cx| this.update(cx, |this, cx| this.read_again(cx))),
            window,
            cx,
        );
    }

    /// Opens the schema window, asking the server for the schema first when it
    /// is not known for this address, or when `again`.
    fn show_schema(&mut self, again: bool, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.doc.url().unwrap_or_default().to_string();
        let problem = |this: &mut Self, text: String, cx: &mut Context<Self>| {
            this.response_message = None;
            this.exchange = Exchange::Done(Box::new(Done {
                outcome: Outcome {
                    error: Some(format!("Schema: {text}")),
                    ..Outcome::default()
                },
                note: None,
            }));
            cx.notify();
        };
        if let Some((known, schema)) = &self.schema {
            if *known == url && !again {
                let this = cx.entity();
                let use_query: schema::Use =
                    std::rc::Rc::new(move |query, variables, window, cx| {
                        this.update(cx, |this, cx| this.use_query(query, variables, window, cx))
                    });
                return schema::open(schema.clone(), use_query, window, cx);
            }
        }
        if self.schema_loading.is_some() || matches!(self.exchange, Exchange::Sending(_)) {
            return;
        }
        // The request as it is, asking about the schema and nothing else.
        let mut doc = self.doc.clone();
        draft::set_text(&mut doc, "body:graphql", graphql::INTROSPECTION);
        for block in [
            "body:graphql:vars",
            "script:pre-request",
            "script:post-response",
            "tests",
            "assert",
            "vars:post-response",
        ] {
            doc.nodes
                .retain(|node| !matches!(&node.item, Item::Block(b) if b.name == block));
        }
        let path = self.path.clone();
        let started = self.session.read(cx).context().and_then(|mut context| {
            context.scripts = false;
            runner::spawn(async move { context.execute(&path, &doc).await })
        });
        let in_flight = match started {
            Ok(in_flight) => in_flight,
            Err(error) => return problem(self, error, cx),
        };
        self.schema_loading = Some(cx.spawn_in(window, async move |this, cx| {
            let schema =
                in_flight
                    .await
                    .and_then(|outcome| match (outcome.response, outcome.error) {
                        (Some(response), _) => {
                            Schema::parse(&String::from_utf8_lossy(&response.body))
                                .map_err(|e| format!("{} {e}", response.status))
                        }
                        (None, error) => Err(error.unwrap_or_default()),
                    });
            let _ = this.update_in(cx, |this, window, cx| {
                this.schema_loading = None;
                match schema {
                    Ok(schema) => {
                        let schema = std::rc::Rc::new(schema);
                        this.completion.schema.replace(Some(schema.clone()));
                        this.schema = Some((url, schema));
                        this.show_schema(false, window, cx);
                    }
                    Err(error) => problem(this, error, cx),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn use_query(
        &mut self,
        query: String,
        variables: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        draft::set_text(&mut self.doc, "body:graphql", &query);
        draft::set_text(&mut self.doc, "body:graphql:vars", &variables);
        self.graphql
            .update(cx, |editor, cx| editor.set_value(query, window, cx));
        self.graphql_vars
            .update(cx, |editor, cx| editor.set_value(variables, window, cx));
        self.sent += 1;
        cx.notify();
    }

    pub(super) fn show_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.session.read(cx).context() {
            Ok(context) => code::open(context, self.path.clone(), self.doc.clone(), window, cx),
            Err(error) => {
                self.response_message = Some(error);
                cx.notify();
            }
        }
    }

    /// Keeps the cookies the answer set and notes what was sent.
    fn remember(&self, outcome: &Outcome, cx: &mut Context<Self>) {
        self.session.update(cx, |session, cx| {
            session.trace.record(outcome);
            cx.notify();
        });
        if outcome.sent.is_none() && outcome.response.is_none() {
            return;
        }
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or_default();
        let entry = HistoryEntry {
            time,
            method: self.doc.method().unwrap_or_default(),
            url: self.doc.url().unwrap_or_default().to_string(),
            status: outcome.response.as_ref().map(|r| r.status),
            millis: outcome
                .response
                .as_ref()
                .map(|r| r.elapsed.as_millis() as u64),
            collection: self.owner.clone().unwrap_or_default(),
            request: self.path.clone(),
        };
        self.session.update(cx, |session, _| {
            session.save_cookies();
            session.record(entry);
        });
    }

    fn finish(&mut self, outcome: Outcome, window: &mut Window, cx: &mut Context<Self>) {
        self.live = None;
        self.remember(&outcome, cx);
        self.sent += 1;
        self.preview_image = outcome.response.as_ref().and_then(|received| {
            let format = image_format(received.header("content-type")?)?;
            Some(Arc::new(Image::from_bytes(format, received.body.clone())))
        });
        // As Bruno's: a new content type chooses the format again.
        let content_type = outcome
            .response
            .as_ref()
            .and_then(|r| r.header("content-type"))
            .map(str::to_string);
        if content_type != self.content_type {
            (self.format, self.preview) = Format::of(content_type.as_deref());
            self.content_type = content_type;
        }
        let drawable = self.preview_image.is_some()
            || outcome
                .response
                .as_ref()
                .is_some_and(|r| is_html(&r.headers));
        self.preview = self.preview && drawable;
        self.response_message = None;
        self.exchange = Exchange::Done(Box::new(Done {
            outcome,
            note: None,
        }));
        self.show_body(window, cx);
    }

    /// Puts the body into the response editor the way the format asks.
    fn show_body(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let format = self.format;
        let Exchange::Done(done) = &mut self.exchange else {
            return;
        };
        if let Some(received) = &done.outcome.response {
            let body = response::display_as(format, &received.body);
            done.note = body.note;
            self.response_body.update(cx, |editor, cx| {
                editor.set_highlighter(body.language, cx);
                editor.set_value(body.text, window, cx);
            });
        }
        cx.notify();
    }

    fn received(&self) -> Option<&brusso_run::Outcome> {
        match &self.exchange {
            Exchange::Done(done) if done.outcome.response.is_some() => Some(&done.outcome),
            _ => None,
        }
    }

    fn copy_response(&mut self, cx: &mut Context<Self>) {
        let Some(response) = self.received().and_then(|o| o.response.as_ref()) else {
            return;
        };
        // The whole body, also when the pane shows only its beginning.
        let text = response::write_as(self.format, &response.body);
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        let message = "Copied";
        self.response_message = Some(message.to_string());
        cx.notify();
    }

    /// Writes the body, byte for byte, where the user says.
    fn save_response(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(response) = self.received().and_then(|o| o.response.as_ref()) else {
            return;
        };
        let body = response.body.clone();
        let extension = extension(response.header("content-type"));
        let folder = crate::ui::home_folder().unwrap_or_default();
        let path = cx.prompt_for_new_path(&folder, Some(&format!("response.{extension}")));
        cx.spawn_in(window, async move |this, cx| {
            let message = match path.await {
                Ok(Ok(Some(path))) => match std::fs::write(&path, body) {
                    Ok(()) => format!("Saved to {}", path.display()),
                    Err(error) => format!("Not saved: {error}"),
                },
                Ok(Ok(None)) => return,
                _ => "The file dialog is not available".to_string(),
            };
            let _ = this.update(cx, |this, cx| {
                this.response_message = Some(message);
                cx.notify();
            });
        })
        .detach();
    }

    /// Re-indents the JSON on screen, keeping `{{variables}}`.
    pub fn prettify(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.request_tab != RequestTab::Body {
            return;
        }
        let graphql = self.doc.body_mode() == "graphql";
        let (editor, block) = match self.doc.body_mode() {
            "json" => (self.body.clone(), None),
            "graphql" => (self.graphql_vars.clone(), Some("body:graphql:vars")),
            _ => return,
        };
        let text = editor.read(cx).value().to_string();
        let Some(pretty) = response::pretty_template(&text) else {
            return;
        };
        match block {
            Some(block) if graphql => draft::set_text(&mut self.doc, block, &pretty),
            _ => draft::set_body(&mut self.doc, "json", &pretty),
        }
        editor.update(cx, |editor, cx| editor.set_value(pretty, window, cx));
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

    fn pick_body_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        let root = self.session.read(cx).root.clone();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = paths.await else {
                return;
            };
            let Some(file) = paths.into_iter().next() else {
                return;
            };
            // Stored relative to the collection, as Bruno does.
            let stored = root
                .as_ref()
                .and_then(|r| file.strip_prefix(r).ok())
                .unwrap_or(&file)
                .display()
                .to_string();
            let _ = this.update_in(cx, |this, window, cx| {
                this.file_path
                    .update(cx, |input, cx| input.set_value(stored.clone(), window, cx));
                let kind = this
                    .doc
                    .body_file()
                    .and_then(|(_, t)| t)
                    .unwrap_or_default();
                draft::set_body_file(&mut this.doc, &stored, &kind);
                cx.notify();
            });
        })
        .detach();
    }

    fn url_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let method = self.doc.method().unwrap_or_else(|| "—".to_string());
        let color = theme::method_color(&method, cx.theme().is_dark());
        let sending = matches!(self.exchange, Exchange::Sending(_));
        let edited = self.is_edited();
        let this = cx.entity();
        let selected = method.clone();

        let method_menu = bruno::button("method")
            .ghost()
            .px(r(8.))
            .child(
                div()
                    .text_size(r(theme::SMALL))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(color)
                    .child(method),
            )
            .dropdown_menu(move |mut menu, _, _| {
                for method in draft::METHODS {
                    let this = this.clone();
                    menu = menu.item(bruno::choice(method, selected == method).on_click(
                        move |_, _, cx| {
                            this.update(cx, |this, cx| {
                                draft::set_method(&mut this.doc, method);
                                cx.notify();
                            })
                        },
                    ));
                }
                menu
            });
        let send = if sending {
            Button::new("cancel")
                .ghost()
                .label("Cancel")
                .on_click(cx.listener(|this, _, window, cx| this.cancel(window, cx)))
        } else {
            Button::new("send")
                .primary()
                .label("Send")
                .tooltip(crate::ui::keys("Send (Ctrl+Enter)"))
                .disabled(self.doc.method().is_none())
                .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)))
        };
        let send = send.xsmall().h(r(33.6)).min_w(r(65.6)).px(r(12.));

        let colors = theme::colors(cx.theme().is_dark());
        let icon = theme::hex(colors.icon);
        let draft = theme::hex(colors.draft);

        h_flex()
            .px(r(16.))
            .pt(r(11.))
            .pb(r(16.))
            .gap(r(8.))
            .items_center()
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .h(r(33.6))
                    .px(r(1.))
                    .gap(r(2.))
                    .items_center()
                    .rounded(r(6.))
                    .border_1()
                    .border_color(cx.theme().border)
                    .child(method_menu)
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.url)
                                .appearance(false)
                                .px(gpui::px(0.))
                                .text_size(r(theme::TEXT)),
                        ),
                    )
                    .child(
                        h_flex()
                            .px(r(4.))
                            .gap(r(4.))
                            .child(
                                bruno::icon_button("code", IconName::Code)
                                    .text_color(icon)
                                    .tooltip("Generate code")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.show_code(window, cx)
                                    })),
                            )
                            .child(
                                bruno::icon_button("save", IconName::Save)
                                    .text_color(if edited { draft } else { icon })
                                    .tooltip(crate::ui::keys("Save (Ctrl+S)"))
                                    .on_click(cx.listener(|this, _, _, cx| this.save(false, cx))),
                            ),
                    ),
            )
            .child(send)
    }

    /// A button that shows the current value and offers `values`.
    fn menu(
        &self,
        id: impl Into<gpui::ElementId>,
        label: &str,
        current: String,
        values: &'static [&'static str],
        apply: impl Fn(&mut Self, &'static str, &mut Window, &mut Context<Self>) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let this = cx.entity();
        let text = if label.is_empty() {
            current.clone()
        } else {
            format!("{label}: {current}")
        };
        h_flex().child(
            Button::new(id)
                .ghost()
                .xsmall()
                .h(r(28.))
                .px(r(8.))
                .dropdown_caret(true)
                .child(div().text_size(r(theme::SMALL)).child(text))
                .dropdown_menu(move |mut menu, _, _| {
                    for &value in values {
                        let this = this.clone();
                        let apply = apply.clone();
                        menu = menu.item(bruno::choice(value, current == value).on_click(
                            move |_, window, cx| {
                                this.update(cx, |this, cx| apply(this, value, window, cx))
                            },
                        ));
                    }
                    menu
                }),
        )
    }

    /// A checkbox stored as `key: true|false` in `block`.
    fn flag(
        &self,
        id: usize,
        block: String,
        key: &'static str,
        label: &'static str,
        default: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let checked = self.doc.get(&block, key).map_or(default, |v| v == "true");
        div().pb_2().child(
            Checkbox::new(("flag", id))
                .label(label)
                .checked(checked)
                .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                    let value = if *checked { "true" } else { "false" };
                    draft::set_field(&mut this.doc, &block, key, value);
                    cx.notify();
                })),
        )
    }

    /// The authentication mode and, outside a request, the modes it may be.
    fn auth_mode_menu(&self, cx: &mut Context<Self>) -> (String, AnyElement) {
        let request = self.kind == FileKind::Request;
        let mode = if request {
            self.doc.auth_mode().to_string()
        } else {
            let default = if self.kind == FileKind::Folder {
                "inherit"
            } else {
                "none"
            };
            self.doc.get("auth", "mode").unwrap_or(default).to_string()
        };
        // A collection has nothing to inherit from.
        const COLLECTION_MODES: [&str; 11] = [
            "none",
            "basic",
            "bearer",
            "apikey",
            "oauth2",
            "digest",
            "oauth1",
            "awsv4",
            "ntlm",
            "wsse",
            "akamai-edgegrid",
        ];
        let modes: &'static [&'static str] = if self.kind == FileKind::Collection {
            &COLLECTION_MODES
        } else {
            &draft::AUTH_MODES
        };
        let menu = self.menu(
            "auth-mode",
            "",
            mode.clone(),
            modes,
            move |this, mode, _, cx| {
                if request {
                    draft::set_auth_mode(&mut this.doc, mode);
                } else {
                    draft::set_field(&mut this.doc, "auth", "mode", mode);
                }
                cx.notify();
            },
            cx,
        );
        (mode, menu.into_any_element())
    }

    fn auth_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let mode = if self.kind == FileKind::Request {
            self.doc.auth_mode().to_string()
        } else {
            let default = if self.kind == FileKind::Folder {
                "inherit"
            } else {
                "none"
            };
            self.doc.get("auth", "mode").unwrap_or(default).to_string()
        };
        let grant = self
            .doc
            .get("auth:oauth2", "grant_type")
            .unwrap_or_default()
            .to_string();
        let block = format!("auth:{mode}");
        let mut fields = Vec::new();
        for (index, field) in auth::FIELDS.iter().enumerate() {
            if field.mode != mode || (mode == "oauth2" && !auth::oauth2_uses(&grant, field.key)) {
                continue;
            }
            fields.push(match field.kind {
                Kind::Text | Kind::Secret => {
                    let Some(state) = &self.auth[index] else {
                        continue;
                    };
                    v_flex()
                        .gap_1()
                        .pb_2()
                        .child(div().text_color(muted).child(field.label))
                        .child(
                            Input::new(state)
                                .small()
                                .when(matches!(field.kind, Kind::Secret), |i| i.mask_toggle()),
                        )
                        .into_any_element()
                }
                Kind::Choice(values) => {
                    let current = self
                        .doc
                        .get(&block, field.key)
                        .filter(|v| !v.is_empty())
                        .unwrap_or(field.default)
                        .to_string();
                    let (block, key) = (block.clone(), field.key);
                    self.menu(
                        ("auth-choice", index),
                        field.label,
                        current,
                        values,
                        move |this, value, _, cx| {
                            draft::set_field(&mut this.doc, &block, key, value);
                            cx.notify();
                        },
                        cx,
                    )
                    .into_any_element()
                }
                Kind::Flag(default) => self
                    .flag(index, block.clone(), field.key, field.label, default, cx)
                    .into_any_element(),
            });
        }
        let hint = match mode.as_str() {
            "none" => Some("No authentication"),
            "inherit" => Some("Uses the authentication of the folder or collection."),
            _ => None,
        };
        v_flex()
            .children(hint.map(|hint| div().text_color(muted).child(hint)))
            .children(fields)
            .into_any_element()
    }

    fn body_tab(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let mode = self.doc.body_mode().to_string();
        let scroll = |id: &'static str, child: AnyElement| {
            div()
                .id(id)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(child)
                .into_any_element()
        };
        let code = |state: &Entity<EditorState>| {
            div()
                .flex_1()
                .min_h_0()
                .child(Editor::new(state).h_full())
                .into_any_element()
        };
        let content = match mode.as_str() {
            "none" => div().text_color(muted).child("No body").into_any_element(),
            "multipartForm" => scroll(
                "multipart-scroll",
                self.multipart.clone().into_any_element(),
            ),
            "formUrlEncoded" => scroll("form-scroll", self.form.clone().into_any_element()),
            "graphql" => v_flex()
                .flex_1()
                .min_h_0()
                .gap_1()
                .child(div().text_color(muted).child("Query"))
                .child(code(&self.graphql))
                .child(div().text_color(muted).child("Variables"))
                .child(code(&self.graphql_vars))
                .into_any_element(),
            "file" => v_flex()
                .gap_1()
                .child(div().text_color(muted).child("File"))
                .child(
                    h_flex()
                        .gap_2()
                        .child(div().flex_1().child(Input::new(&self.file_path).small()))
                        .child(
                            Button::new("browse-body")
                                .outline()
                                .small()
                                .label("Browse…")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.pick_body_file(window, cx)
                                })),
                        ),
                )
                .child(div().text_color(muted).child("Content type"))
                .child(Input::new(&self.file_type).small())
                .into_any_element(),
            mode if is_text_mode(mode) => code(&self.body),
            other => div()
                .text_color(muted)
                .child(format!("Body mode `{other}` is not supported."))
                .into_any_element(),
        };
        v_flex().size_full().child(content).into_any_element()
    }

    /// The request as it is told to an AI model.
    pub fn describe(&self, with_response: bool, masking: &ReportOptions) -> String {
        let response = with_response
            .then(|| self.received().and_then(|o| o.response.as_ref()))
            .flatten();
        let body = response.map(|r| r.text().to_string());
        let response = response
            .zip(body.as_deref())
            .map(|(r, body)| (r.status, r.headers.as_slice(), body));
        ai_describe(&self.doc, response, masking)
    }

    /// The text of a script or documentation block as edited.
    pub fn text_of(&self, block: &str) -> String {
        self.doc.text_block(block).unwrap_or_default().to_string()
    }

    /// Puts `text` into a script or documentation block; it is saved with the
    /// request, not before.
    pub fn put_text(
        &mut self,
        block: &'static str,
        text: &str,
        append: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let old = self.text_of(block);
        let text = if append && !old.trim().is_empty() {
            format!("{}\n\n{text}", old.trim_end())
        } else {
            text.to_string()
        };
        let (editor, tab) = match block {
            "script:pre-request" => (self.pre_script.clone(), RequestTab::Script),
            "script:post-response" => (self.post_script.clone(), RequestTab::Script),
            "tests" => (self.tests.clone(), RequestTab::Tests),
            _ => (self.docs.clone(), RequestTab::Docs),
        };
        draft::set_text(&mut self.doc, block, &text);
        editor.update(cx, |editor, cx| editor.set_value(text, window, cx));
        self.request_tab = tab;
        cx.notify();
    }

    fn ask_ai(&mut self, kind: AiKind, window: &mut Window, cx: &mut Context<Self>) {
        let panel = cx.entity();
        let session = self.session.clone();
        // The window reads this panel, which is busy right now.
        cx.defer_in(window, move |_, window, cx| {
            ai::open(panel, session, kind, window, cx)
        });
    }

    fn request_content(&self, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let section = |title: &'static str| {
            div()
                .pb(r(11.))
                .text_size(r(theme::SMALL))
                .text_color(muted)
                .child(title)
        };
        let code = |state: &Entity<EditorState>| {
            div().flex_1().min_h_0().child(Editor::new(state).h_full())
        };
        let assistant = |kind: AiKind, cx: &mut Context<Self>| {
            h_flex().justify_end().pb_1().child(
                Button::new("ask-ai")
                    .ghost()
                    .small()
                    .label("Write with AI…")
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.ask_ai(kind, window, cx)),
                    ),
            )
        };
        match self.request_tab {
            RequestTab::Params => v_flex()
                .child(section("Query"))
                .child(self.query.clone())
                .child(
                    h_flex()
                        .gap(r(8.))
                        .pb(r(13.))
                        .items_center()
                        .text_size(r(theme::SMALL))
                        .text_color(muted)
                        .child("Path")
                        .child(icon("help").size(r(14.))),
                )
                .when(!self.doc.path_params().is_empty(), |this| {
                    this.child(self.path_params.clone())
                })
                .into_any_element(),
            RequestTab::Headers => self.headers.clone().into_any_element(),
            RequestTab::Vars => v_flex()
                .child(section("Pre Request"))
                .child(self.vars.clone())
                .child(section("Post Response"))
                .child(self.response_vars.clone())
                .into_any_element(),
            RequestTab::Body => self.body_tab(cx),
            RequestTab::Auth => self.auth_tab(cx),
            RequestTab::Script => v_flex()
                .size_full()
                .child(assistant(AiKind::PostResponse, cx))
                .child(section("Pre-request"))
                .child(code(&self.pre_script))
                .child(section("Post-response"))
                .child(code(&self.post_script))
                .into_any_element(),
            RequestTab::Assert => v_flex().child(self.assertions.clone()).into_any_element(),
            RequestTab::Tests => v_flex()
                .size_full()
                .child(assistant(AiKind::Tests, cx))
                .child(code(&self.tests))
                .into_any_element(),
            RequestTab::Docs => v_flex()
                .size_full()
                .child(assistant(AiKind::Docs, cx))
                .child(code(&self.docs))
                .into_any_element(),
            RequestTab::Settings => v_flex()
                .child(self.flag(
                    1000,
                    "settings".into(),
                    "encodeUrl",
                    "Encode the URL",
                    false,
                    cx,
                ))
                .child(self.flag(
                    1001,
                    "settings".into(),
                    "followRedirects",
                    "Follow redirects",
                    true,
                    cx,
                ))
                .child(self.flag(
                    1002,
                    "settings".into(),
                    "forwardAuthorizationHeader",
                    "Keep credentials when redirected to another host",
                    false,
                    cx,
                ))
                .child(section("Maximum redirects"))
                .child(Input::new(&self.max_redirects).small())
                .child(section("Timeout in milliseconds"))
                .child(Input::new(&self.timeout).small())
                .into_any_element(),
        }
    }

    /// A tab's label, saying how much is in it.
    fn tab_label(&self, tab: RequestTab, label: &'static str) -> bruno::Tab {
        let rows = |rows: Vec<KeyValue>| rows.iter().filter(|r| r.enabled).count();
        let doc = &self.doc;
        let filled = |block: &str| doc.text_block(block).is_some_and(|t| !t.trim().is_empty());
        let count = match tab {
            RequestTab::Params => rows(doc.query_params()) + rows(doc.path_params()),
            RequestTab::Headers => rows(doc.headers()),
            RequestTab::Vars => {
                rows(doc.key_values("vars:pre-request")) + rows(doc.response_vars())
            }
            RequestTab::Assert => rows(doc.assertions()),
            _ => 0,
        };
        let marked = match tab {
            RequestTab::Body => doc.body_mode() != "none",
            RequestTab::Auth => {
                !matches!(doc.auth_mode(), "none" | "inherit") && self.kind == FileKind::Request
            }
            RequestTab::Script => filled("script:pre-request") || filled("script:post-response"),
            RequestTab::Tests => filled("tests"),
            RequestTab::Docs => filled("docs"),
            _ => false,
        };
        let mut tab = bruno::Tab::new(label);
        tab.mark = match (count, marked) {
            (0, false) => None,
            (0, true) => Some(bruno::Mark::Dot),
            (n, _) => Some(bruno::Mark::Count(n.to_string().into())),
        };
        tab
    }

    fn request_pane(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tabs = if self.kind == FileKind::Request {
            REQUEST_TABS
        } else {
            SETTINGS_TABS
        };
        let selected = tabs
            .iter()
            .position(|(tab, _)| *tab == self.request_tab)
            .unwrap_or(0);
        // Editors scroll themselves; everything else scrolls here.
        let fills = matches!(
            self.request_tab,
            RequestTab::Body | RequestTab::Script | RequestTab::Tests | RequestTab::Docs
        );
        // What belongs to the open tab sits at the end of the tab line.
        let mut controls = h_flex().flex_shrink_0().gap(r(4.)).items_center();
        match self.request_tab {
            RequestTab::Body if self.kind == FileKind::Request => {
                let mode = self.doc.body_mode().to_string();
                let json = matches!(mode.as_str(), "json" | "graphql");
                controls = controls
                    .child(self.menu(
                        "body-mode",
                        "",
                        mode,
                        &draft::BODY_MODES,
                        |this, mode, window, cx| this.set_body_mode(mode, window, cx),
                        cx,
                    ))
                    .when(self.doc.body_mode() == "graphql", |controls| {
                        controls
                            .child(
                                Button::new("schema")
                                    .ghost()
                                    .xsmall()
                                    .child(div().text_size(r(theme::SMALL)).child("Schema"))
                                    .tooltip("Pick fields from the server's schema")
                                    .loading(self.schema_loading.is_some())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.show_schema(false, window, cx)
                                    })),
                            )
                            .when(self.schema.is_some(), |controls| {
                                controls.child(
                                    Button::new("schema-again")
                                        .ghost()
                                        .xsmall()
                                        .child(
                                            div().text_size(r(theme::SMALL)).child("Reload schema"),
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.show_schema(true, window, cx)
                                        })),
                                )
                            })
                    })
                    .when(json, |controls| {
                        controls.child(
                            Button::new("prettify")
                                .ghost()
                                .xsmall()
                                .child(div().text_size(r(theme::SMALL)).child("Prettify"))
                                .tooltip("Alt+Shift+F")
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.prettify(window, cx)),
                                ),
                        )
                    });
            }
            RequestTab::Auth => {
                controls = controls.child(self.auth_mode_menu(cx).1);
            }
            _ => {}
        }
        let view = cx.entity();
        let line = bruno::tabs(
            "request-tabs",
            tabs.iter()
                .map(|&(tab, label)| self.tab_label(tab, label))
                .collect(),
            selected,
            window,
            cx,
            move |index, _, cx| {
                if let Some(&(tab, _)) = tabs.get(index) {
                    view.update(cx, |this, cx| {
                        this.request_tab = tab;
                        cx.notify();
                    })
                }
            },
        );
        v_flex()
            .size_full()
            .pl(r(16.))
            // The table ends where Bruno's does, before the drag handle.
            .pr(r(23.5))
            .child(
                h_flex()
                    .gap(r(8.))
                    .items_center()
                    .child(div().flex_1().min_w_0().child(line))
                    .child(controls),
            )
            .child(
                div()
                    .id("request-content")
                    .flex_1()
                    .min_h_0()
                    .mt(r(14.5))
                    .pb(r(16.))
                    .when(!fills, |this| this.overflow_y_scroll())
                    .child(self.request_content(cx)),
            )
    }

    fn response_pane(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let dark = cx.theme().is_dark();
        let colors = theme::colors(dark);
        let red = theme::status_color(500, dark);
        let pane = v_flex().size_full();
        let message = |text: String, color| {
            div()
                .p(r(16.))
                .text_color(color)
                .child(SharedString::from(text))
        };
        let done = match &self.exchange {
            Exchange::Idle => {
                let vertical = self.session.read(cx).settings.vertical;
                return pane.child(response_placeholder(vertical, dark));
            }
            Exchange::Sending(_) => {
                let Some(live) = &self.live else {
                    return pane.child(message("Sending…".into(), muted));
                };
                return pane
                    .child(
                        h_flex()
                            .px(r(16.))
                            .py(r(4.))
                            .gap(r(12.))
                            .child(
                                div()
                                    .text_color(theme::status_color(live.status, dark))
                                    .child(format!("{} {}", live.status, live.status_text)),
                            )
                            .child(div().flex_1().text_color(muted).child("Streaming…"))
                            .child(
                                Button::new("stop-stream")
                                    .outline()
                                    .xsmall()
                                    .label("Stop")
                                    .on_click(
                                        cx.listener(|this, _, window, cx| this.cancel(window, cx)),
                                    ),
                            ),
                    )
                    .child(
                        div().flex_1().min_h_0().px(r(16.)).pb(r(16.)).child(
                            Editor::new(&self.response_body)
                                .readonly(true)
                                .bordered(false)
                                .h_full(),
                        ),
                    );
            }
            Exchange::Done(done) => done,
        };
        let outcome = &done.outcome;

        let headers = outcome.response.as_ref().map_or(0, |r| r.headers.len());
        let results = outcome.results().count();
        let passed = outcome.results().filter(|r| r.passed()).count();
        let selected = RESPONSE_TABS
            .iter()
            .position(|tab| *tab == self.response_tab)
            .unwrap_or(0);
        let entity = cx.entity();
        let tabs = bruno::tabs(
            "response-tabs",
            RESPONSE_TABS
                .map(|tab| {
                    let mut item = bruno::Tab::new(match tab {
                        ResponseTab::Response => "Response",
                        ResponseTab::Headers => "Headers",
                        ResponseTab::Timeline => "Timeline",
                        ResponseTab::Tests => "Tests",
                    });
                    if tab == ResponseTab::Headers && headers > 0 {
                        item.mark = Some(bruno::Mark::Count(headers.to_string().into()));
                    }
                    if tab == ResponseTab::Tests && results > 0 {
                        item.mark = Some(bruno::Mark::Count(format!("{passed}/{results}").into()));
                    }
                    item
                })
                .into_iter()
                .collect(),
            selected,
            window,
            cx,
            move |index, _, cx| {
                if let Some(&tab) = RESPONSE_TABS.get(index) {
                    entity.update(cx, |this, cx| {
                        this.response_tab = tab;
                        cx.notify();
                    })
                }
            },
        );

        let (format, drawn) = (self.format, self.preview);
        let preview_possible = outcome
            .response
            .as_ref()
            .is_some_and(|r| self.preview_image.is_some() || is_html(&r.headers));
        let status = outcome.response.as_ref().map(|received| {
            let (for_view, for_more) = (cx.entity(), cx.entity());
            h_flex()
                .flex_shrink_0()
                .gap(r(8.))
                .items_center()
                .text_size(r(theme::SMALL))
                .child(
                    bruno::button("response-format")
                        .outline()
                        .xsmall()
                        .dropdown_caret(true)
                        .child(
                            h_flex()
                                .gap(r(6.))
                                .items_center()
                                .child(
                                    crate::ui::icons::icon(if drawn {
                                        "eye"
                                    } else {
                                        format.icon()
                                    })
                                    .size(r(14.))
                                    .text_color(theme::hex(colors.muted)),
                                )
                                .child(format.label()),
                        )
                        .dropdown_menu(move |mut menu, _, _| {
                            if preview_possible {
                                let this = for_view.clone();
                                menu = menu
                                    .item(bruno::choice("Preview", drawn).on_click(
                                        move |_, window, cx| {
                                            this.update(cx, |this, cx| {
                                                this.preview = !this.preview;
                                                this.response_tab = ResponseTab::Response;
                                                this.show_body(window, cx);
                                            })
                                        },
                                    ))
                                    .separator();
                            }
                            let pick = |menu: gpui_component::menu::PopupMenu, choice: Format| {
                                let this = for_view.clone();
                                menu.item(bruno::choice(choice.label(), format == choice).on_click(
                                    move |_, window, cx| {
                                        this.update(cx, |this, cx| {
                                            this.format = choice;
                                            this.preview = false;
                                            this.response_tab = ResponseTab::Response;
                                            this.show_body(window, cx);
                                        })
                                    },
                                ))
                            };
                            menu = Format::STRUCTURED.into_iter().fold(menu, pick);
                            menu = menu.separator();
                            Format::PLAIN.into_iter().fold(menu, pick)
                        }),
                )
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme::variable_color(
                            (100..300).contains(&received.status),
                            dark,
                        ))
                        .child(format!("{} {}", received.status, received.status_text)),
                )
                .child(
                    div()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(theme::hex(colors.heading))
                        .child(response::format_duration(received.elapsed_ms())),
                )
                .child(
                    div()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(theme::hex(colors.heading))
                        .child(response::format_size(received.size())),
                )
                .child(
                    bruno::action("response-more", "dots")
                        .w(r(20.))
                        .border_1()
                        .border_color(theme::hex(colors.border))
                        .rounded(gpui::px(4.))
                        .dropdown_menu(move |menu, _, _| {
                            let (copy, save, clear) =
                                (for_more.clone(), for_more.clone(), for_more.clone());
                            let variable = for_more.clone();
                            let example = for_more.clone();
                            let examples = for_more.clone();
                            menu.item(bruno::item("Save selection as variable…").on_click(
                                move |_, window, cx| {
                                    variable.update(cx, |this, cx| {
                                        this.selection_to_variable(window, cx)
                                    })
                                },
                            ))
                            .item(bruno::item("Save response as example…").on_click(
                                move |_, window, cx| {
                                    example.update(cx, |this, cx| this.save_example(window, cx))
                                },
                            ))
                            .item(bruno::item("Examples…").on_click(move |_, window, cx| {
                                examples.update(cx, |this, cx| this.show_examples(window, cx))
                            }))
                            .item(bruno::item("Copy response").on_click(move |_, _, cx| {
                                copy.update(cx, |this, cx| this.copy_response(cx))
                            }))
                            .item(bruno::item("Save response to file…").on_click(
                                move |_, window, cx| {
                                    save.update(cx, |this, cx| this.save_response(window, cx))
                                },
                            ))
                            .item(
                                bruno::item("Clear response").on_click(move |_, _, cx| {
                                    clear.update(cx, |this, cx| {
                                        this.exchange = Exchange::Idle;
                                        this.preview_image = None;
                                        cx.notify();
                                    })
                                }),
                            )
                        }),
                )
        });

        let mono = cx.theme().mono_font_family.clone();
        let lines = |text: &str| {
            v_flex()
                .font_family(mono.clone())
                .children(text.lines().map(|line| {
                    div()
                        .min_h(r(20.))
                        .child(SharedString::from(line.to_string()))
                }))
        };
        // What went wrong is shown wherever there is nothing better to show.
        let problems = || {
            let errors = outcome
                .error
                .iter()
                .chain(&outcome.script_errors)
                .map(|e| div().text_color(red).child(SharedString::from(e.clone())));
            let notes = outcome
                .warnings
                .iter()
                .map(|w| div().text_color(muted).child(SharedString::from(w.clone())));
            v_flex()
                .gap_1()
                .children(errors.collect::<Vec<_>>())
                .children(notes.collect::<Vec<_>>())
                .when(outcome.skipped, |this| {
                    this.child(
                        div()
                            .text_color(muted)
                            .child("Skipped by the pre-request script."),
                    )
                })
        };
        let broken = !outcome.script_errors.is_empty();

        let preview = self.response_tab == ResponseTab::Response && self.preview;
        let content: AnyElement =
            match self.response_tab {
                ResponseTab::Response if preview && outcome.response.is_some() => {
                    match (&self.preview_image, &outcome.response) {
                        (Some(image), _) => img(image.clone())
                            .max_w_full()
                            .max_h_full()
                            .into_any_element(),
                        (None, Some(received)) => TextView::html(
                            "response-preview",
                            String::from_utf8_lossy(
                                &received.body[..received.body.len().min(response::MAX_DISPLAY)],
                            )
                            .into_owned(),
                        )
                        .selectable(true)
                        .into_any_element(),
                        _ => div().into_any_element(),
                    }
                }
                ResponseTab::Response if outcome.response.is_some() => v_flex()
                    .size_full()
                    .when(broken, |this| {
                        this.child(div().pb_1().text_color(red).child(format!(
                            "A script failed: {}",
                            outcome.script_errors.join("; ")
                        )))
                    })
                    .children(
                        done.note
                            .clone()
                            .map(|note| div().pb_1().text_color(muted).child(note)),
                    )
                    .child(
                        div().flex_1().min_h_0().child(
                            Editor::new(&self.response_body)
                                .readonly(true)
                                .bordered(false)
                                .h_full(),
                        ),
                    )
                    .into_any_element(),
                ResponseTab::Response => problems().into_any_element(),
                ResponseTab::Headers => {
                    let line = theme::hex(colors.table_border);
                    let cell = || div().px(r(8.)).py(r(5.)).min_w_0();
                    let row = |name: SharedString, value: SharedString| {
                        h_flex()
                            .items_stretch()
                            .border_b_1()
                            .border_color(line)
                            .child(
                                cell()
                                    .w(gpui::relative(0.35))
                                    .flex_shrink_0()
                                    .border_r_1()
                                    .border_color(line)
                                    .child(name),
                            )
                            .child(cell().flex_1().child(value))
                    };
                    v_flex()
                        .border_1()
                        .border_b_0()
                        .border_color(line)
                        .text_size(r(theme::SMALL))
                        .child(
                            row("Name".into(), "Value".into())
                                .bg(theme::hex(colors.sidebar))
                                .text_color(theme::hex(colors.heading))
                                .font_weight(gpui::FontWeight::MEDIUM),
                        )
                        .children(
                            outcome.response.iter().flat_map(|r| &r.headers).map(
                                |(name, value)| row(name.clone().into(), value.clone().into()),
                            ),
                        )
                        .into_any_element()
                }
                ResponseTab::Timeline => v_flex()
                    .gap_2()
                    .child(problems())
                    .children(outcome.sent.as_ref().map(|sent| lines(&describe(sent))))
                    .children(
                        outcome
                            .response
                            .iter()
                            .flat_map(|r| &r.redirects)
                            .map(|to| div().text_color(muted).child(format!("Redirected to {to}"))),
                    )
                    .when(!outcome.logs.is_empty(), |this| {
                        this.child(div().text_color(muted).child("Console"))
                            .children(
                                outcome
                                    .logs
                                    .iter()
                                    .map(|log| lines(&format!("{}: {}", log.level, log.text))),
                            )
                    })
                    .into_any_element(),
                ResponseTab::Tests => {
                    let row = |result: &brusso_run::TestResult| {
                        let ok = result.passed();
                        v_flex()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_color(theme::status_color(
                                                if ok { 200 } else { 500 },
                                                dark,
                                            ))
                                            .child(if ok { "✓" } else { "✕" }),
                                    )
                                    .child(SharedString::from(result.description.clone())),
                            )
                            .children(result.error.clone().map(|error| {
                                div()
                                    .pl_4()
                                    .text_color(red)
                                    .child(SharedString::from(error))
                            }))
                    };
                    v_flex()
                        .gap_1()
                        .when(results == 0, |this| {
                            this.child(
                                div()
                                    .text_color(muted)
                                    .child("This request has no tests or assertions."),
                            )
                        })
                        .when(broken, |this| this.child(problems()))
                        .when(!outcome.tests.is_empty(), |this| {
                            this.child(div().text_color(muted).child("Tests"))
                                .children(outcome.tests.iter().map(row))
                        })
                        .when(!outcome.assertions.is_empty(), |this| {
                            this.child(div().pt_2().text_color(muted).child("Assertions"))
                                .children(outcome.assertions.iter().map(row))
                        })
                        .into_any_element()
                }
            };
        let editor =
            self.response_tab == ResponseTab::Response && outcome.response.is_some() && !preview;

        pane.child(
            h_flex()
                .px(r(16.))
                .gap(r(8.))
                .justify_between()
                .items_center()
                .child(div().flex_1().min_w_0().child(tabs))
                .children(status),
        )
        .children(
            self.response_message
                .clone()
                .map(|m| div().px(r(16.)).pt(r(4.)).text_color(muted).child(m)),
        )
        .child(
            div()
                .id("response-content")
                .flex_1()
                .min_h_0()
                .mt(r(16.))
                .px(r(16.))
                .pb(r(16.))
                .when(!editor, |this| this.overflow_y_scroll())
                .child(content),
        )
    }

    /// Puts the cursor where typing is most likely.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        if self.kind == FileKind::Request && self.doc.url().unwrap_or_default().is_empty() {
            self.url.update(cx, |input, cx| input.focus(window, cx));
        }
    }
}

/// What Bruno shows before the first answer: its paper plane and three keys.
fn response_placeholder(vertical: bool, dark: bool) -> impl IntoElement {
    let colors = theme::colors(dark);
    let plane = theme::hex(if dark { 0x666666 } else { 0xe5e5e5 });
    let keys = [
        ("Send Request", "Ctrl + Enter"),
        ("New Request", "Ctrl + N"),
        ("Edit Environments", "Ctrl + E"),
    ];
    let column = |right: bool| {
        v_flex()
            .flex_1()
            .px(r(4.))
            .when(right, |this| this.items_end())
            .children(keys.map(|(label, key)| {
                h_flex().px(r(4.)).h(r(35.5)).child(if right {
                    label.to_string()
                } else {
                    crate::ui::keys(key)
                })
            }))
    };
    v_flex()
        .size_full()
        .overflow_hidden()
        .text_color(theme::hex(colors.foreground))
        .map(|this| {
            if vertical {
                this.justify_center().p(r(16.))
            } else {
                // A fifth of the width, as `padding-top: 20%` gives.
                this.pt(r(110.)).pl(r(4.))
            }
        })
        .child(
            h_flex().justify_center().child(
                icon("send-thin")
                    .size(r(if vertical { 80. } else { 150. }))
                    .text_color(plane),
            ),
        )
        .child(
            h_flex()
                .items_start()
                .mt(r(if vertical { 8. } else { 17. }))
                .child(column(true))
                .child(column(false)),
        )
}

/// The image kinds that can be drawn.
fn image_format(content_type: &str) -> Option<ImageFormat> {
    match content_type
        .split(';')
        .next()?
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "image/png" => Some(ImageFormat::Png),
        "image/jpeg" => Some(ImageFormat::Jpeg),
        "image/gif" => Some(ImageFormat::Gif),
        "image/webp" => Some(ImageFormat::Webp),
        "image/svg+xml" => Some(ImageFormat::Svg),
        "image/bmp" => Some(ImageFormat::Bmp),
        _ => None,
    }
}

fn is_html(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(name, value)| {
        name.eq_ignore_ascii_case("content-type") && value.to_ascii_lowercase().contains("html")
    })
}

/// The file name ending that suits a response.
fn extension(content_type: Option<&str>) -> &'static str {
    let kind = content_type.unwrap_or_default().to_ascii_lowercase();
    let kind = kind.split(';').next().unwrap_or_default().trim();
    match kind {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/svg+xml" => "svg",
        "application/pdf" => "pdf",
        "application/zip" => "zip",
        "text/html" => "html",
        "text/csv" => "csv",
        "text/plain" => "txt",
        k if k.ends_with("json") => "json",
        k if k.ends_with("xml") => "xml",
        _ => "bin",
    }
}

/// The request as it went out. Credentials are masked.
fn describe(sent: &brusso_run::Sent) -> String {
    let mut out = format!("> {} {}\n", sent.method, sent.url);
    for (name, value) in &sent.headers {
        let secret = ["authorization", "cookie", "x-wsse", "x-amz-security-token"]
            .iter()
            .any(|s| name.eq_ignore_ascii_case(s));
        let value = if secret { "••••••" } else { value };
        out.push_str(&format!("> {name}: {value}\n"));
    }
    if !sent.body.is_empty() {
        out.push('\n');
        out.push_str(&sent.body);
    }
    out
}

impl Render for RequestPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.kind == FileKind::Request {
            self.sync_variables(window, cx);
        }
        if let Some(socket) = &self.socket {
            let vertical = self.session.read(cx).settings.vertical;
            return v_flex()
                .size_full()
                .child(self.title_bar(cx))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(self.socket_view(socket, vertical, window, cx)),
                )
                .into_any_element();
        }
        let request = self.kind == FileKind::Request;
        let vertical = self.session.read(cx).settings.vertical;

        v_flex()
            .size_full()
            .child(self.title_bar(cx))
            .when(request, |this| this.child(self.url_bar(cx)))
            .child(div().flex_1().min_h_0().child(if request {
                let split = if vertical {
                    v_resizable("split-below")
                } else {
                    h_resizable("split")
                };
                let rem = window.rem_size();
                let css = |v: f32| r(v).to_pixels(rem);
                let settings = &self.session.read(cx).settings;
                let size = if vertical {
                    css(380.)
                } else {
                    let sidebar = if settings.sidebar_hidden {
                        css(0.)
                    } else {
                        css(250.)
                    };
                    // And the drag handle beside it.
                    ((window.viewport_size().width - sidebar) / 2.2).max(css(350.)) + css(7.5)
                };
                split
                    .child(
                        resizable_panel()
                            .size(size)
                            .child(self.request_pane(window, cx)),
                    )
                    .child(resizable_panel().child(self.response_pane(window, cx)))
                    .into_any_element()
            } else {
                self.request_pane(window, cx).into_any_element()
            }))
            .into_any_element()
    }
}
