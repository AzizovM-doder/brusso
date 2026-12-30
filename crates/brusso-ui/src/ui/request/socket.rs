//! What the request panel is for a WebSocket request: saved messages to send,
//! and the log of the connection.

use std::time::Instant;

use brusso_http::{SocketCommand, SocketEvent};
use brusso_run::ws::{self, Message};
use gpui::{
    div, prelude::FluentBuilder as _, px, AppContext as _, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Editor, EditorState, Input, InputEvent, InputState},
    menu::{DropdownMenu as _, PopupMenuItem},
    resizable::{h_resizable, resizable_panel, v_resizable},
    tab::{Tab, TabBar},
    v_flex, ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _,
};
use gpui_kit_assets::IconName;
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

use super::{RequestPanel, RequestTab};
use crate::{runner, ui::theme};

const MAX_LINES: usize = 500;
const MAX_SHOWN: usize = 4000;
const KINDS: [&str; 3] = ["text", "json", "xml"];
const TABS: [(RequestTab, &str); 3] = [
    (RequestTab::Body, "Message"),
    (RequestTab::Headers, "Headers"),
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

pub(super) struct Socket {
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
        messages: &[Message],
        window: &mut Window,
        cx: &mut Context<RequestPanel>,
        subscriptions: &mut Vec<gpui::Subscription>,
    ) -> Self {
        let first = messages.first().cloned().unwrap_or_default();
        let composer = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(highlighter(&first.kind))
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
        let mut messages = ws::messages(&self.doc);
        let selected = socket.selected;
        let mut message = messages.get(selected).cloned().unwrap_or(Message {
            name: "message 1".into(),
            kind: "text".into(),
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
        ws::set_messages(&mut self.doc, &messages);
        cx.notify();
    }

    fn select_message(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(socket) = &mut self.socket else {
            return;
        };
        socket.selected = index;
        let message = ws::messages(&self.doc)
            .get(index)
            .cloned()
            .unwrap_or_default();
        socket.composer.clone().update(cx, |editor, cx| {
            editor.set_highlighter(highlighter(&message.kind), cx);
            editor.set_value(message.content, window, cx);
        });
        socket
            .name
            .clone()
            .update(cx, |input, cx| input.set_value(message.name, window, cx));
        cx.notify();
    }

    fn add_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut messages = ws::messages(&self.doc);
        messages.push(Message {
            name: format!("message {}", messages.len() + 1),
            kind: "json".into(),
            content: String::new(),
        });
        ws::set_messages(&mut self.doc, &messages);
        self.select_message(messages.len() - 1, window, cx);
    }

    fn remove_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(socket) = &self.socket else { return };
        let mut messages = ws::messages(&self.doc);
        if socket.selected >= messages.len() {
            return;
        }
        let selected = socket.selected;
        messages.remove(selected);
        ws::set_messages(&mut self.doc, &messages);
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
            Ok(target)
        });
        let Some(socket) = &mut self.socket else {
            return;
        };
        socket.since = Instant::now();
        let target = match target {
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
            brusso_http::socket(&target.url, &target.headers, receiver, move |event| {
                let _ = events.send(event);
            })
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

    pub(super) fn disconnect(&mut self, cx: &mut Context<Self>) {
        let Some(socket) = &mut self.socket else {
            return;
        };
        match &socket.link {
            // The server's answer to the closing arrives as `Closed`.
            Some(link) if link.open => {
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
        let Some(socket) = &self.socket else { return };
        let text = socket.composer.read(cx).value().to_string();
        let text = match self.session.read(cx).context() {
            Ok(context) => context.filled(&self.path, &self.doc, &text),
            Err(_) => text,
        };
        if let Some(link) = socket.link.as_ref().filter(|link| link.open) {
            let _ = link.commands.send(SocketCommand::Send(text));
        }
    }

    /// Ctrl+Enter: connects, then sends the message.
    pub(super) fn socket_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self
            .socket
            .as_ref()
            .map(|s| s.link.as_ref().map(|l| l.open))
        {
            Some(Some(true)) => self.send_message(cx),
            Some(None) => self.connect(window, cx),
            _ => {}
        }
    }

    pub(super) fn socket_view(
        &self,
        socket: &Socket,
        vertical: bool,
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
            .children(self.variable_strip(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .border_t_1()
                    .border_color(border)
                    .child(
                        split
                            .child(resizable_panel().child(self.message_pane(socket, cx)))
                            .child(resizable_panel().child(self.log_pane(socket, cx))),
                    ),
            )
    }

    fn socket_bar(&self, socket: &Socket, cx: &mut Context<Self>) -> impl IntoElement {
        let edited = self.is_edited();
        let accent = cx.theme().primary;
        let muted = cx.theme().muted_foreground;
        let connect = if socket.link.is_some() {
            Button::new("disconnect")
                .outline()
                .small()
                .label("Disconnect")
                .on_click(cx.listener(|this, _, _, cx| this.disconnect(cx)))
        } else {
            Button::new("connect")
                .primary()
                .small()
                .label("Connect")
                .tooltip("Ctrl+Enter")
                .on_click(cx.listener(|this, _, window, cx| this.connect(window, cx)))
        };
        div().px_3().py_2().child(
            h_flex()
                .h(px(36.))
                .px_2()
                .gap_2()
                .items_center()
                .rounded_md()
                .border_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme::method_color("WS", cx.theme().is_dark()))
                        .child("WS"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&self.url).appearance(false)),
                )
                .child(
                    Button::new("save")
                        .ghost()
                        .small()
                        .icon(IconName::Save)
                        .text_color(if edited { accent } else { muted })
                        .tooltip("Save (Ctrl+S)")
                        .on_click(cx.listener(|this, _, _, cx| this.save(false, cx))),
                )
                .child(connect),
        )
    }

    fn message_pane(&self, socket: &Socket, cx: &mut Context<Self>) -> impl IntoElement {
        let selected_tab = TABS
            .iter()
            .position(|(tab, _)| *tab == self.request_tab)
            .unwrap_or(0);
        let content = if self.request_tab == RequestTab::Body {
            self.composer(socket, cx).into_any_element()
        } else {
            div()
                .id("socket-content")
                .size_full()
                .overflow_y_scroll()
                .child(self.request_content(cx))
                .into_any_element()
        };
        v_flex()
            .size_full()
            .child(
                TabBar::new("socket-tabs")
                    .px_2()
                    .underline()
                    .small()
                    .selected_index(selected_tab)
                    .on_click(cx.listener(|this, index: &usize, _, cx| {
                        if let Some(&(tab, _)) = TABS.get(*index) {
                            this.request_tab = tab;
                            cx.notify();
                        }
                    }))
                    .children(TABS.iter().map(|&(_, label)| Tab::new().label(label))),
            )
            .child(div().flex_1().min_h_0().p_3().child(content))
    }

    fn composer(&self, socket: &Socket, cx: &mut Context<Self>) -> impl IntoElement {
        let messages = ws::messages(&self.doc);
        let kind = messages
            .get(socket.selected)
            .map_or_else(|| "text".to_string(), |m| m.kind.clone());
        let open = socket.link.as_ref().is_some_and(|link| link.open);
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
                    .child(
                        Button::new("message-kind")
                            .ghost()
                            .small()
                            .dropdown_caret(true)
                            .label(SharedString::from(kind))
                            .dropdown_menu(move |mut menu, _, _| {
                                for kind in KINDS {
                                    let this = this.clone();
                                    menu = menu.item(
                                        PopupMenuItem::new(kind).checked(current == kind).on_click(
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
            .child(
                h_flex().justify_end().child(
                    Button::new("send-message")
                        .primary()
                        .small()
                        .label("Send message")
                        .tooltip("Ctrl+Enter")
                        .disabled(!open)
                        .on_click(cx.listener(|this, _, _, cx| this.send_message(cx))),
                ),
            )
    }

    fn log_pane(&self, socket: &Socket, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let dark = cx.theme().is_dark();
        let red = theme::status_color(500, dark);
        let green = theme::status_color(200, dark);
        let (state, color) = match &socket.link {
            Some(link) if link.open => ("Connected", green),
            Some(_) => ("Connecting…", muted),
            None => ("Not connected", muted),
        };
        v_flex()
            .size_full()
            .text_sm()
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
                                    .w(px(56.))
                                    .flex_shrink_0()
                                    .text_color(muted)
                                    .child(format!("{:.1}s", line.after)),
                            )
                            .child(
                                div()
                                    .w(px(12.))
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
