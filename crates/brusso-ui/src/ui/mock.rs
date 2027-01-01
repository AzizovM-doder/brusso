//! The mock server window. The server keeps running after the window is
//! closed, until Stop or until Brusso quits.

use crate::ui::bruno::BrunoDialog as _;
use std::{path::PathBuf, time::Duration};

use brusso_run::{
    collection::Collection,
    mock::{self, Mock, Route},
};
use gpui::{
    div, px, App, AppContext as _, ClipboardItem, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Task, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    h_flex,
    input::{Input, InputState},
    v_flex, ActiveTheme as _, Sizable as _, WindowExt as _,
};

use super::theme;

/// As many log lines as the window shows.
const SHOWN: usize = 100;

pub struct MockView {
    root: PathBuf,
    port: Entity<InputState>,
    delay: Entity<InputState>,
    /// An OpenAPI file to answer from instead of the saved examples.
    spec: Entity<InputState>,
    routes: Vec<Route>,
    problems: Vec<String>,
    server: Option<Mock>,
    /// What went wrong.
    note: Option<String>,
    starting: Option<Task<()>>,
    /// Redraws the log while the server runs.
    watch: Option<Task<()>>,
}

impl MockView {
    pub fn new(root: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = |value: &str, window: &mut Window, cx: &mut Context<Self>| {
            let value = value.to_string();
            cx.new(|cx| {
                let mut state = InputState::new(window, cx);
                state.set_value(value, window, cx);
                state
            })
        };
        MockView {
            root,
            port: field("4000", window, cx),
            delay: field("0", window, cx),
            spec: cx.new(|cx| {
                InputState::new(window, cx).placeholder("openapi.yaml (empty: saved examples)")
            }),
            routes: Vec::new(),
            problems: Vec::new(),
            server: None,
            note: None,
            starting: None,
            watch: None,
        }
    }

    /// Reads the examples again.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let spec = self.spec.read(cx).value().trim().to_string();
        let found = if spec.is_empty() {
            Collection::open(&self.root)
                .map(|collection| mock::routes(&collection))
                .map_err(|e| e.to_string())
        } else {
            // A relative path starts at the collection.
            brusso_run::port::openapi_routes(&self.root.join(spec))
                .map(|routes| (routes, Vec::new()))
        };
        match found {
            Ok(found) => {
                (self.routes, self.problems) = found;
                if let Some(server) = &self.server {
                    server.set_routes(self.routes.clone());
                }
            }
            Err(error) => {
                self.routes.clear();
                self.problems = vec![error];
            }
        }
        cx.notify();
    }

    fn delay(&self, cx: &App) -> Result<Duration, String> {
        let text = self.delay.read(cx).value().trim().to_string();
        if text.is_empty() {
            return Ok(Duration::ZERO);
        }
        text.parse::<u64>()
            .ok()
            .filter(|ms| *ms <= 600_000)
            .map(Duration::from_millis)
            .ok_or_else(|| "The delay is a number of milliseconds.".to_string())
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        self.note = None;
        let port = self.port.read(cx).value().trim().parse::<u16>();
        let (port, delay) = match (port, self.delay(cx)) {
            (Ok(port), Ok(delay)) => (port, delay),
            (Err(_), _) => {
                self.note = Some("The port is a number up to 65535.".to_string());
                return cx.notify();
            }
            (_, Err(error)) => {
                self.note = Some(error);
                return cx.notify();
            }
        };
        self.reload(cx);
        let routes = self.routes.clone();
        let started = crate::runner::spawn(Mock::start(port, routes, delay, None));
        self.starting = Some(cx.spawn(async move |this, cx| {
            let result = match started {
                Ok(in_flight) => in_flight.await.and_then(|r| r),
                Err(error) => Err(error),
            };
            let _ = this.update(cx, |this, cx| {
                this.starting = None;
                match result {
                    Ok(server) => {
                        this.server = Some(server);
                        this.follow(cx);
                    }
                    Err(error) => this.note = Some(error),
                }
                cx.notify();
            });
        }));
    }

    fn follow(&mut self, cx: &mut Context<Self>) {
        self.watch = Some(cx.spawn(async move |this, cx| {
            let mut seen = None;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let running = this.update(cx, |this, cx| {
                    let Some(server) = &this.server else {
                        return false;
                    };
                    let log = server.log();
                    let newest = (log.len(), log.first().cloned());
                    if seen.as_ref() != Some(&newest) {
                        seen = Some(newest);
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
        self.starting = None;
        self.watch = None;
        cx.notify();
    }
}

impl Render for MockView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let dark = cx.theme().is_dark();
        let red = theme::status_color(500, dark);
        let border = cx.theme().border;
        let url = self.server.as_ref().map(Mock::url);

        let controls = match &url {
            Some(url) => {
                let copied = url.clone();
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .text_color(theme::status_color(200, dark))
                            .child(SharedString::from(format!("Running on {url}"))),
                    )
                    .child(
                        Button::new("mock-copy")
                            .outline()
                            .small()
                            .label("Copy URL")
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()))
                            }),
                    )
                    .child(
                        Button::new("mock-stop")
                            .danger()
                            .small()
                            .label("Stop")
                            .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                    )
            }
            None => h_flex()
                .gap_2()
                .child("Port")
                .child(div().w(px(90.)).child(Input::new(&self.port).small()))
                .child("Delay (ms)")
                .child(div().w(px(90.)).child(Input::new(&self.delay).small()))
                .child(
                    Button::new("mock-start")
                        .primary()
                        .small()
                        .label("Start")
                        .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
                ),
        };

        let routes =
            self.routes.iter().map(|route| {
                h_flex()
                    .gap_3()
                    .child(
                        div()
                            .w(px(60.))
                            .child(SharedString::from(route.method.clone())),
                    )
                    .child(div().flex_1().child(SharedString::from(route.path.clone())))
                    .child(
                        div()
                            .text_color(theme::status_color(route.example.status, dark))
                            .child(SharedString::from(route.example.status.to_string())),
                    )
                    .child(div().w(px(220.)).truncate().text_color(muted).child(
                        SharedString::from(format!("{} / {}", route.request, route.example.name)),
                    ))
            });

        let log = self.server.as_ref().map(Mock::log).unwrap_or_default();
        let log_lines =
            log.iter().take(SHOWN).map(|entry| {
                h_flex()
                    .gap_3()
                    .child(
                        div()
                            .w(px(60.))
                            .child(SharedString::from(entry.method.clone())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .child(SharedString::from(entry.path.clone())),
                    )
                    .child(
                        div()
                            .text_color(theme::status_color(entry.status, dark))
                            .child(SharedString::from(entry.status.to_string())),
                    )
                    .child(div().w(px(220.)).truncate().text_color(muted).child(
                        SharedString::from(
                            entry.route.clone().unwrap_or_else(|| "no match".into()),
                        ),
                    ))
            });

        let list = |id: &'static str| {
            v_flex()
                .id(id)
                .max_h(px(180.))
                .overflow_y_scroll()
                .gap_1()
                .p_2()
                .border_1()
                .border_color(border)
                .rounded_md()
        };

        v_flex()
            .gap_2()
            .child(div().text_color(muted).child(
                "Answers with the saved response examples of this collection, \
                 on this computer only.",
            ))
            .child(controls)
            .child(
                h_flex()
                    .gap_2()
                    .child("OpenAPI file")
                    .child(div().flex_1().child(Input::new(&self.spec).small())),
            )
            .children(
                self.note
                    .clone()
                    .map(|note| div().text_color(red).child(SharedString::from(note))),
            )
            .children(
                self.problems
                    .iter()
                    .map(|p| div().text_color(red).child(SharedString::from(p.clone()))),
            )
            .child(
                h_flex()
                    .justify_between()
                    .child(SharedString::from(format!(
                        "Routes ({})",
                        self.routes.len()
                    )))
                    .child(
                        Button::new("mock-reload")
                            .ghost()
                            .small()
                            .label("Reload")
                            .on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
                    ),
            )
            .child(if self.routes.is_empty() {
                list("mock-routes").child(div().text_color(muted).child(
                    "No examples yet. Send a request, then choose \
                     “Save response as example…” in the response menu.",
                ))
            } else {
                list("mock-routes").children(routes.collect::<Vec<_>>())
            })
            .child(div().child("Request log"))
            .child(if log.is_empty() {
                list("mock-log").child(div().text_color(muted).child("Nothing received yet."))
            } else {
                list("mock-log").children(log_lines.collect::<Vec<_>>())
            })
    }
}

/// Shows the window of `view`.
pub fn open(view: Entity<MockView>, window: &mut Window, cx: &mut App) {
    view.update(cx, |view, cx| view.reload(cx));
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .bruno("Mock server")
            .w(px(760.))
            .child(view.clone())
            .footer(
                DialogFooter::new().child(
                    Button::new("close")
                        .ghost()
                        .label("Close")
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
    });
}
