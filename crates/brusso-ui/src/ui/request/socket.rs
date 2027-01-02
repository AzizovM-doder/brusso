//! What the request panel is for a WebSocket or gRPC request: saved messages
//! to send, and the log of the connection.

use std::{path::PathBuf, time::Instant};

use brusso_bru::Document;
use brusso_http::{
    grpc::{self, GrpcEvent},
    Client, SocketCommand, SocketEvent,
};
use brusso_run::{
    draft,
    protocols::{self, Message},
    Target,
};
use gpui::{
    div, prelude::FluentBuilder as _, AppContext as _, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, Task, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Editor, EditorState, Input, InputEvent, InputState},
    menu::DropdownMenu as _,
    resizable::{h_resizable, resizable_panel, v_resizable},
    v_flex, ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _,
};
use gpui_kit_assets::IconName;
use prost_reflect::MethodDescriptor;
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

use super::{RequestPanel, RequestTab};
use crate::{
    runner,
    ui::{
        bruno,
        theme::{self, r},
    },
};

const MAX_LINES: usize = 500;
const MAX_SHOWN: usize = 4000;
const KINDS: [&str; 3] = ["text", "json", "xml"];
const SOCKET_TABS: [(RequestTab, &str); 4] = [
    (RequestTab::Body, "Message"),
    (RequestTab::Headers, "Headers"),
    (RequestTab::Auth, "Auth"),
    (RequestTab::Docs, "Docs"),
];
const GRPC_TABS: [(RequestTab, &str); 5] = [
    (RequestTab::Body, "Message"),
    (RequestTab::Headers, "Metadata"),
    (RequestTab::Auth, "Auth"),
    (RequestTab::Params, "Proto"),
    (RequestTab::Docs, "Docs"),
];

struct Line {
    /// Seconds since the connection was asked for.
    after: f32,
    sign: &'static str,
    text: String,
    problem: bool,
}

struct Link {
    commands: UnboundedSender<SocketCommand>,
    open: bool,
    /// Dropping it ends the connection.
    _task: Task<()>,
}

/// The methods a gRPC request can call.
struct Grpc {
    /// The `.proto` file, relative to the collection; empty for reflection.
    proto: Entity<InputState>,
    methods: Vec<MethodDescriptor>,
    /// Where `methods` were read from.
    source: Option<String>,
    loading: Option<Task<()>>,
}

pub(super) struct Socket {
    grpc: Option<Grpc>,
    composer: Entity<EditorState>,
    name: Entity<InputState>,
    selected: usize,
    log: Vec<Line>,
    link: Option<Link>,
    since: Instant,
    scroll: ScrollHandle,
}

fn highlighter(kind: &str) -> &'static str {
    match kind {
        "json" => "json",
        "xml" => "html",
        _ => "text",
    }
}

impl Socket {
    pub(super) fn new(
        doc: &Document,
        window: &mut Window,
        cx: &mut Context<RequestPanel>,
        subscriptions: &mut Vec<gpui::Subscription>,
    ) -> Self {
        let messages = protocols::messages(doc);
        let grpc = protocols::is_grpc(doc).then(|| {
            let path = doc.get("grpc", "protoPath").unwrap_or_default().to_string();
            let proto = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("protos/service.proto (empty: server reflection)")
                    .default_value(path)
            });
            subscriptions.push(cx.subscribe(&proto, |this, proto, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let path = proto.read(cx).value().trim().to_string();
                    if path != this.doc.get("grpc", "protoPath").unwrap_or_default() {
                        draft::set_field(&mut this.doc, "grpc", "protoPath", &path);
                        cx.notify();
                    }
                }
            }));
            Grpc {
                proto,
                methods: Vec::new(),
                source: None,
                loading: None,
            }
        });
        let first = messages.first().cloned().unwrap_or_default();
        // gRPC messages are written as JSON.
        let language = if grpc.is_some() {
            "json"
        } else {
            highlighter(&first.kind)
        };
        let composer = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language)
                .default_value(first.content)
        });
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Message name")
                .default_value(first.name)
        });
        subscriptions.push(
            cx.subscribe(&composer, |this, composer, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let value = composer.read(cx).value().to_string();
                    this.edit_message(|m| m.content = value, cx);
                }
            }),
        );
        subscriptions.push(cx.subscribe(&name, |this, name, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let value = name.read(cx).value().to_string();
                this.edit_message(|m| m.name = value, cx);
            }
        }));
        Socket {
            grpc,
            composer,
            name,
            selected: 0,
            log: Vec::new(),
            link: None,
            since: Instant::now(),
            scroll: ScrollHandle::new(),
        }
    }

    fn note(&mut self, sign: &'static str, mut text: String, problem: bool) {
        if text.len() > MAX_SHOWN {
            let mut end = MAX_SHOWN;
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text.truncate(end);
            text.push('…');
        }
        self.log.push(Line {
            after: self.since.elapsed().as_secs_f32(),
            sign,
            text,
            problem,
        });
        if self.log.len() > MAX_LINES {
            self.log.drain(..self.log.len() - MAX_LINES);
        }
        self.scroll.scroll_to_bottom();
    }
}

impl RequestPanel {
    /// Changes the selected saved message, making the first one when the file
    /// has none.
    fn edit_message(&mut self, change: impl FnOnce(&mut Message), cx: &mut Context<Self>) {
        let Some(socket) = &self.socket else { return };
        let mut messages = protocols::messages(&self.doc);
        let selected = socket.selected;
        let kind = if socket.grpc.is_some() { "" } else { "text" };
        let mut message = messages.get(selected).cloned().unwrap_or(Message {
            name: "message 1".into(),
            kind: kind.into(),
            content: String::new(),
        });
        let before = message.clone();
        change(&mut message);
        // Filling a field from the file is not an edit.
        if message == before {
            return;
        }
        match messages.get_mut(selected) {
            Some(slot) => *slot = message,
            None => messages.push(message),
        }
        protocols::set_messages(&mut self.doc, &messages);
        cx.notify();
    }

    fn select_message(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(socket) = &mut self.socket else {
            return;
        };
        socket.selected = index;
        let message = protocols::messages(&self.doc)
            .get(index)
            .cloned()
            .unwrap_or_default();
        let language = if socket.grpc.is_some() {
            "json"
        } else {
            highlighter(&message.kind)
        };
        socket.composer.clone().update(cx, |editor, cx| {
            editor.set_highlighter(language, cx);
            editor.set_value(message.content, window, cx);
        });
        socket
            .name
            .clone()
            .update(cx, |input, cx| input.set_value(message.name, window, cx));
        cx.notify();
    }

    fn add_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut messages = protocols::messages(&self.doc);
        let grpc = protocols::is_grpc(&self.doc);
        messages.push(Message {
            name: format!("message {}", messages.len() + 1),
            kind: if grpc { "" } else { "json" }.into(),
            content: String::new(),
        });
        protocols::set_messages(&mut self.doc, &messages);
        self.select_message(messages.len() - 1, window, cx);
    }

    fn remove_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(socket) = &self.socket else { return };
        let mut messages = protocols::messages(&self.doc);
        if socket.selected >= messages.len() {
            return;
        }
        let selected = socket.selected;
        messages.remove(selected);
        protocols::set_messages(&mut self.doc, &messages);
        self.select_message(selected.saturating_sub(1), window, cx);
    }

    fn set_message_kind(&mut self, kind: &'static str, cx: &mut Context<Self>) {
        self.edit_message(|m| m.kind = kind.to_string(), cx);
        if let Some(socket) = &self.socket {
            socket.composer.clone().update(cx, |editor, cx| {
                editor.set_highlighter(highlighter(kind), cx)
            });
        }
        cx.notify();
    }

    pub(super) fn connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.socket.as_ref().is_some_and(|s| s.grpc.is_some()) {
            return self.invoke(window, cx);
        }
        let target = self.session.read(cx).context().and_then(|context| {
            let mut target = context.socket_target(&self.path, &self.doc)?;
            // The jar knows the address as `http`.
            let has_cookie = target
                .headers
                .iter()
                .any(|(n, _)| n.eq_ignore_ascii_case("cookie"));
            let http = target.url.replacen("ws", "http", 1);
            if let Some(cookie) = context.client.cookies_for(&http).filter(|_| !has_cookie) {
                target.headers.push(("cookie".to_string(), cookie));
            }
            Ok((context.connection(&self.path, &self.doc), target))
        });
        let Some(socket) = &mut self.socket else {
            return;
        };
        socket.since = Instant::now();
        let (client, target) = match target {
            Ok(target) => target,
            Err(error) => {
                socket.note("✕", error, true);
                cx.notify();
                return;
            }
        };
        socket.note("…", format!("Connecting to {}", target.url), false);
        if !target.unresolved.is_empty() {
            let names = target.unresolved.join(", ");
            socket.note("!", format!("unresolved variables: {names}"), true);
        }
        let (commands, receiver) = unbounded_channel();
        let (events, mut seen) = unbounded_channel();
        let started = runner::spawn(async move {
            brusso_http::socket(
                &client,
                &target.url,
                &target.headers,
                receiver,
                move |event| {
                    let _ = events.send(event);
                },
            )
            .await
        });
        let in_flight = match started {
            Ok(in_flight) => in_flight,
            Err(error) => {
                socket.note("✕", error, true);
                cx.notify();
                return;
            }
        };
        let task = cx.spawn_in(window, async move |this, cx| {
            let _connection = in_flight;
            while let Some(event) = seen.recv().await {
                if this
                    .update(cx, |this, cx| this.socket_event(event, cx))
                    .is_err()
                {
                    return;
                }
            }
        });
        socket.link = Some(Link {
            commands,
            open: false,
            _task: task,
        });
        cx.notify();
    }

    fn socket_event(&mut self, event: SocketEvent, cx: &mut Context<Self>) {
        let Some(socket) = &mut self.socket else {
            return;
        };
        match event {
            SocketEvent::Opened { status, .. } => {
                if let Some(link) = &mut socket.link {
                    link.open = true;
                }
                socket.note("✓", format!("Connected ({status})"), false);
            }
            SocketEvent::Sent(text) => socket.note("↑", text, false),
            SocketEvent::Received(text) => socket.note("↓", text, false),
            SocketEvent::ReceivedBinary { length, start } => {
                socket.note("↓", format!("binary, {length} bytes: {start}"), false)
            }
            SocketEvent::Closed(reason) => {
                socket.link = None;
                let reason = if reason.is_empty() {
                    String::new()
                } else {
                    format!(": {reason}")
                };
                socket.note("✕", format!("Closed{reason}"), false);
            }
            SocketEvent::Failed(error) => {
                socket.link = None;
                socket.note("✕", error, true);
            }
        }
        cx.notify();
    }

    /// Where the request goes, with its variables filled in.
    /// Where to connect, and with which client.
    fn target(&self, cx: &Context<Self>) -> Result<(Client, Target), String> {
        let context = self.session.read(cx).context()?;
        let target = context.socket_target(&self.path, &self.doc)?;
        Ok((context.connection(&self.path, &self.doc), target))
    }

    /// The `.proto` file, or else the server, that says what can be called.
    fn method_source(
        &self,
        cx: &Context<Self>,
    ) -> Result<(Option<PathBuf>, Client, Target), String> {
        let (client, target) = self.target(cx)?;
        let proto = self.doc.get("grpc", "protoPath").unwrap_or_default().trim();
        if proto.is_empty() {
            return Ok((None, client, target));
        }
        let root = self.session.read(cx).root.clone().unwrap_or_default();
        Ok((Some(root.join(proto)), client, target))
    }

    /// Reads what can be called, then makes the call if `then_invoke`.
    fn load_methods(&mut self, then_invoke: bool, window: &mut Window, cx: &mut Context<Self>) {
        let source = self.method_source(cx);
        let root = self.session.read(cx).root.clone();
        let Some(socket) = &mut self.socket else {
            return;
        };
        let (proto, client, target) = match source {
            Ok(source) => source,
            Err(error) => {
                socket.note("✕", error, true);
                cx.notify();
                return;
            }
        };
        let name = source_name(proto.as_deref(), &target);
        let reading = runner::spawn(async move {
            match proto {
                Some(proto) => grpc::load_proto(&proto, root.as_slice()),
                None => grpc::reflect(&client, &target.url, &target.headers).await,
            }
        });
        let reading = match reading {
            Ok(reading) => reading,
            Err(error) => {
                socket.note("✕", error, true);
                cx.notify();
                return;
            }
        };
        let task = cx.spawn_in(window, async move |this, cx| {
            let pool = reading.await.and_then(|pool| pool);
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(socket) = &mut this.socket else {
                    return;
                };
                let Some(state) = &mut socket.grpc else {
                    return;
                };
                state.loading = None;
                match pool {
                    Ok(pool) => {
                        state.methods = grpc::methods(&pool);
                        state.source = Some(name.clone());
                        let count = state.methods.len();
                        socket.note("…", format!("{count} methods in {name}"), false);
                        if then_invoke && count > 0 {
                            this.invoke(window, cx);
                        }
                    }
                    Err(error) => socket.note("✕", error, true),
                }
                cx.notify();
            });
        });
        if let Some(state) = &mut socket.grpc {
            state.loading = Some(task);
        }
        cx.notify();
    }

    fn choose_method(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(method) = self
            .socket
            .as_ref()
            .and_then(|s| s.grpc.as_ref())
            .and_then(|g| g.methods.get(index))
        else {
            return;
        };
        let (path, kind) = (grpc::method_path(method), grpc::method_type(method));
        draft::set_field(&mut self.doc, "grpc", "method", &path);
        draft::set_field(&mut self.doc, "grpc", "methodType", kind);
        cx.notify();
    }

    /// The description of the method the request names, if it is loaded.
    fn grpc_method(&self) -> Option<MethodDescriptor> {
        let path = self.doc.get("grpc", "method")?.trim_start_matches('/');
        let state = self.socket.as_ref()?.grpc.as_ref()?;
        state
            .methods
            .iter()
            .find(|m| grpc::method_path(m).trim_start_matches('/') == path)
            .cloned()
    }

    /// Fills the message with every field of what the method takes.
    fn use_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(method) = self.grpc_method() else {
            if let Some(socket) = &mut self.socket {
                socket.note("!", "Load the methods and choose one first.".into(), true);
            }
            cx.notify();
            return;
        };
        let text = grpc::template(&method.input());
        if let Some(socket) = &self.socket {
            let editor = socket.composer.clone();
            let value = text.clone();
            editor.update(cx, |editor, cx| editor.set_value(value, window, cx));
        }
        self.edit_message(|m| m.content = text, cx);
    }

    fn invoke(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.socket.as_ref().and_then(|s| s.grpc.as_ref()) else {
            return;
        };
        if state.loading.is_some() {
            return;
        }
        // The methods come from the file or server the request names now.
        let current = self
            .method_source(cx)
            .ok()
            .map(|(proto, _, target)| source_name(proto.as_deref(), &target));
        if state.methods.is_empty() || current != state.source {
            return self.load_methods(true, window, cx);
        }
        let method = self.grpc_method();
        let target = self.target(cx);
        let message = self.filled_message(cx);
        let Some(socket) = &mut self.socket else {
            return;
        };
        socket.since = Instant::now();
        let (client, target) = match target {
            Ok(target) => target,
            Err(error) => {
                socket.note("✕", error, true);
                cx.notify();
                return;
            }
        };
        let Some(method) = method else {
            socket.note("✕", "Choose a method first.".into(), true);
            cx.notify();
            return;
        };
        let path = grpc::method_path(&method);
        socket.note(
            "…",
            format!("{}{path}", target.url.trim_end_matches('/')),
            false,
        );
        if !target.unresolved.is_empty() {
            let names = target.unresolved.join(", ");
            socket.note("!", format!("unresolved variables: {names}"), true);
        }
        let (commands, receiver) = unbounded_channel();
        // A method that takes one message is given the one in the editor.
        if !method.is_client_streaming() {
            let _ = commands.send(SocketCommand::Send(message));
        }
        let (events, mut seen) = unbounded_channel();
        let started = runner::spawn(async move {
            let report = move |event| {
                let _ = events.send(event);
            };
            grpc::call(
                &client,
                &target.url,
                method,
                &target.headers,
                receiver,
                report,
            )
            .await
        });
        let in_flight = match started {
            Ok(in_flight) => in_flight,
            Err(error) => {
                socket.note("✕", error, true);
                cx.notify();
                return;
            }
        };
        let task = cx.spawn_in(window, async move |this, cx| {
            let _call = in_flight;
            while let Some(event) = seen.recv().await {
                if this
                    .update(cx, |this, cx| this.grpc_event(event, cx))
                    .is_err()
                {
                    return;
                }
            }
        });
        socket.link = Some(Link {
            commands,
            // Messages can be sent right away: they wait for the connection.
            open: true,
            _task: task,
        });
        cx.notify();
    }

    fn grpc_event(&mut self, event: GrpcEvent, cx: &mut Context<Self>) {
        let Some(socket) = &mut self.socket else {
            return;
        };
        let listed = |pairs: Vec<(String, String)>| {
            pairs
                .into_iter()
                .map(|(n, v)| format!("\n{n}: {v}"))
                .collect::<String>()
        };
        match event {
            GrpcEvent::Opened { metadata } => {
                socket.note("✓", format!("Headers{}", listed(metadata)), false)
            }
            GrpcEvent::Sent(text) => socket.note("↑", text, false),
            GrpcEvent::Received(text) => socket.note("↓", text, false),
            GrpcEvent::Rejected(error) => socket.note("!", error, true),
            GrpcEvent::Finished {
                code,
                name,
                message,
                metadata,
            } => {
                socket.link = None;
                let text = format!("{code} {name} {message}");
                let text = format!("{}{}", text.trim_end(), listed(metadata));
                let sign = if code == 0 { "■" } else { "✕" };
                socket.note(sign, text, code != 0);
            }
            GrpcEvent::Failed(error) => {
                socket.link = None;
                socket.note("✕", error, true);
            }
        }
        cx.notify();
    }

    /// No more messages will follow.
    fn end_stream(&mut self, cx: &mut Context<Self>) {
        if let Some(socket) = &mut self.socket {
            if let Some(link) = &socket.link {
                let _ = link.commands.send(SocketCommand::Close);
                socket.note("…", "No more messages".into(), false);
            }
        }
        cx.notify();
    }

    /// The message in the editor with its variables filled in.
    fn filled_message(&self, cx: &Context<Self>) -> String {
        let Some(socket) = &self.socket else {
            return String::new();
        };
        let text = socket.composer.read(cx).value().to_string();
        match self.session.read(cx).context() {
            Ok(context) => context.filled(&self.path, &self.doc, &text),
            Err(_) => text,
        }
    }

    pub(super) fn disconnect(&mut self, cx: &mut Context<Self>) {
        let Some(socket) = &mut self.socket else {
            return;
        };
        // A gRPC call is cancelled by dropping it.
        let grpc = socket.grpc.is_some();
        match &socket.link {
            // The server's answer to the closing arrives as `Closed`.
            Some(link) if link.open && !grpc => {
                let _ = link.commands.send(SocketCommand::Close);
            }
            Some(_) => {
                socket.link = None;
                socket.note("✕", "Cancelled".to_string(), false);
            }
            None => {}
        }
        cx.notify();
    }

    fn send_message(&mut self, cx: &mut Context<Self>) {
        let text = self.filled_message(cx);
        let Some(socket) = &self.socket else { return };
        if let Some(link) = socket.link.as_ref().filter(|link| link.open) {
            let _ = link.commands.send(SocketCommand::Send(text));
        }
    }

    /// Ctrl+Enter: connects, then sends the message.
    pub(super) fn socket_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let one_message = self.grpc_method().is_some_and(|m| !m.is_client_streaming());
        let link = self
            .socket
            .as_ref()
            .map(|s| s.link.as_ref().map(|l| l.open));
        match link {
            // The call is under way and takes nothing more.
            Some(Some(true)) if one_message => {}
            Some(Some(true)) => self.send_message(cx),
            Some(None) => self.connect(window, cx),
            _ => {}
        }
    }

    pub(super) fn socket_view(
        &self,
        socket: &Socket,
        vertical: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let border = cx.theme().border;
        let split = if vertical {
            v_resizable("socket-below")
        } else {
            h_resizable("socket-split")
        };
        v_flex()
            .size_full()
            .child(self.socket_bar(socket, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .border_t_1()
                    .border_color(border)
                    .child(
                        split
                            .child(resizable_panel().child(self.message_pane(socket, window, cx)))
                            .child(resizable_panel().child(self.log_pane(socket, cx))),
                    ),
            )
    }

    fn socket_bar(&self, socket: &Socket, cx: &mut Context<Self>) -> impl IntoElement {
        let edited = self.is_edited();
        let accent = cx.theme().primary;
        let muted = cx.theme().muted_foreground;
        let grpc = socket.grpc.as_ref();
        let (start, stop) = if grpc.is_some() {
            ("Invoke", "Cancel")
        } else {
            ("Connect", "Disconnect")
        };
        let connect = if socket.link.is_some() {
            Button::new("disconnect")
                .outline()
                .small()
                .label(stop)
                .on_click(cx.listener(|this, _, _, cx| this.disconnect(cx)))
        } else {
            Button::new("connect")
                .primary()
                .small()
                .label(start)
                .tooltip(crate::ui::keys("Ctrl+Enter"))
                .loading(grpc.is_some_and(|g| g.loading.is_some()))
                .on_click(cx.listener(|this, _, window, cx| this.connect(window, cx)))
        };
        let label = if grpc.is_some() { "gRPC" } else { "WS" };
        div().px(r(16.)).pt(r(12.)).pb(r(16.)).child(
            h_flex()
                .h(r(33.6))
                .px(r(8.))
                .gap(r(8.))
                .items_center()
                .rounded(r(6.))
                .border_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .text_size(r(theme::SMALL))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(theme::method_color(label, cx.theme().is_dark()))
                        .child(label),
                )
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(&self.url)
                            .appearance(false)
                            .text_size(r(theme::TEXT)),
                    ),
                )
                .children(grpc.map(|state| self.method_menu(state, cx)))
                .child(
                    Button::new("save")
                        .ghost()
                        .small()
                        .icon(IconName::Save)
                        .text_color(if edited { accent } else { muted })
                        .tooltip(crate::ui::keys("Save (Ctrl+S)"))
                        .on_click(cx.listener(|this, _, _, cx| this.save(false, cx))),
                )
                .child(connect),
        )
    }

    fn method_menu(&self, state: &Grpc, cx: &mut Context<Self>) -> impl IntoElement {
        let chosen = self
            .doc
            .get("grpc", "method")
            .unwrap_or_default()
            .trim_start_matches('/')
            .to_string();
        let label = if chosen.is_empty() {
            "Select method".to_string()
        } else {
            chosen.clone()
        };
        let methods: Vec<(String, &'static str)> = state
            .methods
            .iter()
            .map(|m| {
                let path = grpc::method_path(m).trim_start_matches('/').to_string();
                (path, grpc::method_type(m))
            })
            .collect();
        let this = cx.entity();
        Button::new("grpc-method")
            .ghost()
            .small()
            .dropdown_caret(true)
            .label(SharedString::from(label))
            .dropdown_menu(move |mut menu, _, _| {
                for (index, (path, kind)) in methods.iter().enumerate() {
                    let this = this.clone();
                    let text = SharedString::from(format!("{path}  ({kind})"));
                    menu = menu.item(bruno::choice(text, *path == chosen).on_click(
                        move |_, _, cx| this.update(cx, |this, cx| this.choose_method(index, cx)),
                    ));
                }
                let this = this.clone();
                let load = if methods.is_empty() {
                    "Load methods"
                } else {
                    "Reload methods"
                };
                menu.item(bruno::item(load).on_click(move |_, window, cx| {
                    this.update(cx, |this, cx| this.load_methods(false, window, cx))
                }))
            })
    }

    fn proto_tab(&self, state: &Grpc, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let loaded = match &state.source {
            Some(source) => format!("{} methods from {source}", state.methods.len()),
            None => "Methods are not loaded yet.".to_string(),
        };
        v_flex()
            .gap_2()
            .child(
                div()
                    .text_color(muted)
                    .child(".proto file, from the collection folder"),
            )
            .child(Input::new(&state.proto).small())
            .child(
                h_flex().child(
                    Button::new("load-methods")
                        .outline()
                        .small()
                        .label("Load methods")
                        .loading(state.loading.is_some())
                        .on_click(
                            cx.listener(|this, _, window, cx| this.load_methods(false, window, cx)),
                        ),
                ),
            )
            .child(div().text_color(muted).child(SharedString::from(loaded)))
    }

    fn message_pane(
        &self,
        socket: &Socket,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tabs: &'static [(RequestTab, &str)] = if socket.grpc.is_some() {
            &GRPC_TABS
        } else {
            &SOCKET_TABS
        };
        let selected_tab = tabs
            .iter()
            .position(|(tab, _)| *tab == self.request_tab)
            .unwrap_or(0);
        let content = if self.request_tab == RequestTab::Body {
            self.composer(socket, cx).into_any_element()
        } else if let (RequestTab::Params, Some(state)) = (self.request_tab, &socket.grpc) {
            self.proto_tab(state, cx).into_any_element()
        } else {
            div()
                .id("socket-content")
                .size_full()
                .overflow_y_scroll()
                .child(self.request_content(cx))
                .into_any_element()
        };
        let view = cx.entity();
        let line = bruno::tabs(
            "socket-tabs",
            tabs.iter()
                .map(|&(_, label)| bruno::Tab::new(label))
                .collect(),
            selected_tab,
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
        // The choice of authentication sits at the end of the tab line.
        let mode = (self.request_tab == RequestTab::Auth).then(|| self.auth_mode_menu(cx).1);
        let line = h_flex()
            .gap(r(8.))
            .items_center()
            .child(div().flex_1().min_w_0().child(line))
            .children(mode);
        v_flex().size_full().px(r(16.)).child(line).child(
            div()
                .flex_1()
                .min_h_0()
                .mt(r(16.))
                .pb(r(16.))
                .child(content),
        )
    }

    fn composer(&self, socket: &Socket, cx: &mut Context<Self>) -> impl IntoElement {
        let messages = protocols::messages(&self.doc);
        let kind = messages
            .get(socket.selected)
            .map_or_else(|| "text".to_string(), |m| m.kind.clone());
        let open = socket.link.as_ref().is_some_and(|link| link.open);
        // Only a stream of messages has something to send into.
        let streams =
            socket.grpc.is_none() || self.grpc_method().is_some_and(|m| m.is_client_streaming());
        let websocket = socket.grpc.is_none();
        let this = cx.entity();
        let current = kind.clone();
        let chips = messages.iter().enumerate().map(|(index, message)| {
            let label = if message.name.is_empty() {
                format!("message {}", index + 1)
            } else {
                message.name.clone()
            };
            Button::new(("message", index))
                .ghost()
                .xsmall()
                .selected(index == socket.selected)
                .label(label)
                .on_click(
                    cx.listener(move |this, _, window, cx| this.select_message(index, window, cx)),
                )
        });
        v_flex()
            .size_full()
            .gap_2()
            .child(
                h_flex().gap_1().flex_wrap().children(chips).child(
                    Button::new("add-message")
                        .ghost()
                        .xsmall()
                        .label("+ New message")
                        .on_click(cx.listener(|this, _, window, cx| this.add_message(window, cx))),
                ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&socket.name).small()))
                    .when(!websocket, |row| {
                        row.child(
                            Button::new("template")
                                .ghost()
                                .small()
                                .label("Template")
                                .tooltip("Every field of the method's message")
                                .on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.use_template(window, cx)
                                    }),
                                ),
                        )
                    })
                    .when(websocket, |row| {
                        row.child(
                            Button::new("message-kind")
                                .ghost()
                                .small()
                                .dropdown_caret(true)
                                .label(SharedString::from(kind))
                                .dropdown_menu(move |mut menu, _, _| {
                                    for kind in KINDS {
                                        let this = this.clone();
                                        menu = menu.item(
                                            bruno::choice(kind, current == kind).on_click(
                                                move |_, _, cx| {
                                                    this.update(cx, |this, cx| {
                                                        this.set_message_kind(kind, cx)
                                                    })
                                                },
                                            ),
                                        );
                                    }
                                    menu
                                }),
                        )
                    })
                    .when(!messages.is_empty(), |row| {
                        row.child(
                            Button::new("remove-message")
                                .ghost()
                                .small()
                                .label("Remove")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.remove_message(window, cx)
                                })),
                        )
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(Editor::new(&socket.composer).h_full()),
            )
            .when(streams, |column| {
                column.child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .when(!websocket, |row| {
                            row.child(
                                Button::new("end-stream")
                                    .outline()
                                    .small()
                                    .label("End stream")
                                    .disabled(!open)
                                    .on_click(cx.listener(|this, _, _, cx| this.end_stream(cx))),
                            )
                        })
                        .child(
                            Button::new("send-message")
                                .primary()
                                .small()
                                .label("Send message")
                                .tooltip(crate::ui::keys("Ctrl+Enter"))
                                .disabled(!open)
                                .on_click(cx.listener(|this, _, _, cx| this.send_message(cx))),
                        ),
                )
            })
    }

    fn log_pane(&self, socket: &Socket, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let dark = cx.theme().is_dark();
        let red = theme::status_color(500, dark);
        let green = theme::status_color(200, dark);
        let (state, color) = match (&socket.link, &socket.grpc) {
            (Some(_), Some(_)) => ("Calling…", green),
            (None, Some(_)) => ("No call in progress", muted),
            (Some(link), None) if link.open => ("Connected", green),
            (Some(_), None) => ("Connecting…", muted),
            (None, None) => ("Not connected", muted),
        };
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .px_3()
                    .py_1()
                    .justify_between()
                    .child(div().text_color(color).child(state))
                    .child(
                        Button::new("clear-log")
                            .ghost()
                            .xsmall()
                            .label("Clear")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(socket) = &mut this.socket {
                                    socket.log.clear();
                                }
                                cx.notify();
                            })),
                    ),
            )
            .child(
                v_flex()
                    .id("socket-log")
                    .flex_1()
                    .min_h_0()
                    .px_3()
                    .pb_2()
                    .gap_1()
                    .overflow_y_scroll()
                    .track_scroll(&socket.scroll)
                    .font_family(cx.theme().mono_font_family.clone())
                    .children(socket.log.iter().map(|line| {
                        h_flex()
                            .flex_shrink_0()
                            .gap_2()
                            .items_start()
                            .child(
                                div()
                                    .w(r(56.))
                                    .flex_shrink_0()
                                    .text_color(muted)
                                    .child(format!("{:.1}s", line.after)),
                            )
                            .child(
                                div()
                                    .w(r(12.))
                                    .flex_shrink_0()
                                    .text_color(if line.problem { red } else { muted })
                                    .child(line.sign),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .when(line.problem, |d| d.text_color(red))
                                    .child(SharedString::from(line.text.clone())),
                            )
                    })),
            )
    }
}

/// What the methods were read from, to know when to read them again.
fn source_name(proto: Option<&std::path::Path>, target: &Target) -> String {
    proto.map_or_else(|| target.url.clone(), |p| p.display().to_string())
}
