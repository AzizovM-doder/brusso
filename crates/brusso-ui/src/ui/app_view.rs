//! The tab of an App: its code, and the button that opens it in the browser.

use std::{path::PathBuf, time::Duration};

use brusso_run::apps::{self, App as Served};
use gpui::{
    div, px, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Task, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{Editor, EditorState, InputEvent},
    v_flex, ActiveTheme as _, Disableable as _, Sizable as _,
};

use super::{session::Session, theme};

pub struct AppView {
    path: PathBuf,
    session: Entity<Session>,
    editor: Entity<EditorState>,
    source: apps::Source,
    enabled: bool,
    server: Option<Served>,
    /// What went wrong.
    note: Option<String>,
    starting: Option<Task<()>>,
    watch: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl AppView {
    /// `source` is what [`apps::read`] gave for `path`.
    pub fn new(
        path: PathBuf,
        source: apps::Source,
        session: Entity<Session>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let code = if source.code.is_empty() && !source.standalone {
            apps::TEMPLATE_REQUEST.to_string()
        } else {
            source.code.clone()
        };
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("html")
                .default_value(code)
        });
        let subscriptions = vec![
            cx.subscribe(&editor, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            // A served App follows the chosen environment.
            cx.observe(&session, |this, session, cx| {
                if let (Some(server), Ok(context)) = (&this.server, session.read(cx).context()) {
                    server.set_context(context);
                }
            }),
        ];
        // A request that has no App yet gets one that Bruno would show.
        let enabled = source.enabled || (source.code.is_empty() && !source.standalone);
        AppView {
            path,
            session,
            editor,
            enabled,
            source,
            server: None,
            note: None,
            starting: None,
            watch: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn name(&self) -> String {
        self.source.name.clone()
    }

    fn code(&self, cx: &gpui::App) -> String {
        self.editor
            .read(cx)
            .value()
            .trim_end_matches('\n')
            .to_string()
    }

    /// Whether there is something to save. The starting template of a request
    /// that has no App counts only once it is changed.
    pub fn is_edited(&self, cx: &gpui::App) -> bool {
        let code = self.code(cx);
        if self.source.code.is_empty() && !self.source.standalone {
            return code != apps::TEMPLATE_REQUEST.trim_end_matches('\n');
        }
        code != self.source.code.trim_end_matches('\n') || self.enabled != self.source.enabled
    }

    pub fn save(&mut self, cx: &mut Context<Self>) -> bool {
        let result = apps::write(&self.path, &self.code(cx), self.enabled)
            .and_then(|()| apps::read(&self.path));
        let saved = match result {
            Ok(source) => {
                self.source = source;
                self.note = None;
                true
            }
            Err(error) => {
                self.note = Some(format!("Not saved: {error}"));
                false
            }
        };
        cx.notify();
        saved
    }

    /// Saves, serves the App and opens it.
    fn open(&mut self, cx: &mut Context<Self>) {
        let unsaved_template = self.source.code.is_empty() && !self.source.standalone;
        if (unsaved_template || self.is_edited(cx)) && !self.save(cx) {
            return;
        }
        let context = match self.session.read(cx).context() {
            Ok(context) => context,
            Err(error) => {
                self.note = Some(error);
                return cx.notify();
            }
        };
        if let Some(server) = &self.server {
            server.set_context(context);
            return cx.open_url(&server.url());
        }
        let started = crate::runner::spawn(Served::start(self.path.clone(), context));
        self.starting = Some(cx.spawn(async move |this, cx| {
            let result = match started {
                Ok(in_flight) => in_flight.await.and_then(|r| r),
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |this, cx| {
                this.starting = None;
                match result {
                    Ok(server) => {
                        cx.open_url(&server.url());
                        this.server = Some(server);
                        this.follow(cx);
                    }
                    Err(error) => this.note = Some(error),
                }
                cx.notify();
            });
        }));
    }

    /// Redraws when the App logs something.
    fn follow(&mut self, cx: &mut Context<Self>) {
        self.watch = Some(cx.spawn(async move |this, cx| {
            let mut seen = Vec::new();
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(700))
                    .await;
                let running = this.update(cx, |this, cx| {
                    let Some(server) = &this.server else {
                        return false;
                    };
                    let log = server.log();
                    if log != seen {
                        seen = log;
                        cx.notify();
                    }
                    true
                });
                if !matches!(running, Ok(true)) {
                    break;
                }
            }
        }));
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        self.server = None;
        self.watch = None;
        self.starting = None;
        cx.notify();
    }
}

impl Render for AppView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let dark = cx.theme().is_dark();
        let edited = self.is_edited(cx);
        let log = self.server.as_ref().map(Served::log).unwrap_or_default();

        let mut bar = h_flex()
            .gap_2()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(SharedString::from(self.source.name.clone())),
            )
            .child(
                Button::new("app-open")
                    .primary()
                    .small()
                    .label("Open in browser")
                    .on_click(cx.listener(|this, _, _, cx| this.open(cx))),
            )
            .child(
                Button::new("app-save")
                    .outline()
                    .small()
                    .label("Save")
                    .disabled(!edited)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.save(cx);
                    })),
            );
        if self.server.is_some() {
            bar = bar.child(
                Button::new("app-stop")
                    .danger()
                    .small()
                    .label("Stop")
                    .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
            );
        }

        let mut view =
            v_flex()
                .size_full()
                .gap_2()
                .p_3()
                .child(bar)
                .child(div().text_color(muted).child(
                    "HTML with window.bru.ctx, as in a Bruno App. It runs in your browser and can \
                 send this collection’s requests: open only code you trust.",
                ));
        if !self.source.standalone {
            view = view.child(
                Checkbox::new("app-enabled")
                    .label("Enabled (Bruno then shows it instead of the response)")
                    .checked(self.enabled)
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        this.enabled = *on;
                        cx.notify();
                    })),
            );
        }
        if let Some(note) = &self.note {
            view = view.child(
                div()
                    .text_color(theme::status_color(500, dark))
                    .child(SharedString::from(note.clone())),
            );
        }
        if let Some(server) = &self.server {
            view = view.child(div().text_color(theme::status_color(200, dark)).child(
                SharedString::from(format!(
                    "Served on this computer, {}",
                    server.url().split("/?").next().unwrap_or_default()
                )),
            ));
        }
        view = view.child(
            div()
                .flex_1()
                .min_h_0()
                .child(Editor::new(&self.editor).h_full()),
        );
        if !log.is_empty() {
            view = view.child(
                v_flex()
                    .id("app-log")
                    .max_h(px(110.))
                    .overflow_y_scroll()
                    .text_xs()
                    .text_color(muted)
                    .children(
                        log.into_iter()
                            .map(|line| div().child(SharedString::from(line))),
                    ),
            );
        }
        view
    }
}
