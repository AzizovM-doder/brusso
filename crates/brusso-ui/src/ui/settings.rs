//! The application's settings dialog.

use crate::ui::bruno::BrunoDialog as _;
use gpui::{
    div, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    Styled as _, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    dialog::DialogFooter,
    h_flex,
    input::{Input, InputState},
    v_flex, ActiveTheme as _, Sizable as _, WindowExt as _,
};

use super::session::Session;

struct Form {
    session: Entity<Session>,
    verify_tls: bool,
    cookies: bool,
    scripts: bool,
    timeout: Entity<InputState>,
    proxy: Entity<InputState>,
    delay: Entity<InputState>,
    ca_file: Entity<InputState>,
}

impl Form {
    /// Stores what the form shows. Cookies and tokens start over only if a
    /// network setting changed.
    fn apply(&self, cx: &mut App) -> Option<String> {
        let number =
            |input: &Entity<InputState>| input.read(cx).value().trim().parse().unwrap_or(0);
        let timeout_ms = number(&self.timeout);
        let runner_delay_ms = number(&self.delay);
        let proxy = self.proxy.read(cx).value().trim().to_string();
        let ca_file = self.ca_file.read(cx).value().trim().to_string();
        let (verify_tls, cookies, scripts) = (self.verify_tls, self.cookies, self.scripts);
        self.session.update(cx, |session, cx| {
            let network = session.settings.verify_tls != verify_tls
                || session.settings.cookies != cookies
                || session.settings.proxy != proxy
                || session.settings.ca_file != ca_file;
            let settings = &mut session.settings;
            settings.verify_tls = verify_tls;
            settings.cookies = cookies;
            settings.scripts = scripts;
            settings.timeout_ms = timeout_ms;
            settings.runner_delay_ms = runner_delay_ms;
            settings.proxy = proxy;
            settings.ca_file = ca_file;
            if network {
                session.rebuild_client();
            }
            cx.notify();
            let saved = session.store.save_settings(&session.settings);
            session
                .client_error
                .clone()
                .or_else(|| saved.err().map(|e| format!("settings not saved: {e}")))
        })
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let check = |id: &'static str,
                     label: &'static str,
                     value: bool,
                     set: fn(&mut Form, bool),
                     cx: &mut Context<Self>| {
            Checkbox::new(id)
                .label(label)
                .checked(value)
                .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                    set(this, *checked);
                    cx.notify();
                }))
        };
        let text = |label: &'static str, input: &Entity<InputState>| {
            v_flex()
                .gap_1()
                .child(div().text_color(muted).child(label))
                .child(Input::new(input).small())
        };
        v_flex()
            .gap_3()
            .child(check(
                "verify-tls",
                "Check server certificates (SSL/TLS)",
                self.verify_tls,
                |f, v| f.verify_tls = v,
                cx,
            ))
            .child(check(
                "cookies",
                "Keep and send cookies",
                self.cookies,
                |f, v| f.cookies = v,
                cx,
            ))
            .child(check(
                "scripts",
                "Run scripts, assertions and tests",
                self.scripts,
                |f, v| f.scripts = v,
                cx,
            ))
            .child(text("Request timeout in ms (0: no limit)", &self.timeout))
            .child(text("Proxy URL (empty: the system's)", &self.proxy))
            .child(text(
                "Extra CA certificates, a PEM file (optional)",
                &self.ca_file,
            ))
            .child(text("Runner delay between requests in ms", &self.delay))
            .child(
                div()
                    .text_color(muted)
                    .child("Zoom: Ctrl +, Ctrl -, Ctrl 0. Response beside or below: Ctrl J."),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("clear-cookies")
                            .outline()
                            .small()
                            .label("Clear cookies and tokens")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.session.update(cx, |session, _| {
                                    session.cookies.clear();
                                    session.save_cookies();
                                    session.rebuild_client();
                                });
                            })),
                    )
                    .child(
                        Button::new("clear-variables")
                            .outline()
                            .small()
                            .label("Clear script variables")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.session.read(cx).state.clear();
                            })),
                    ),
            )
    }
}

/// Opens the dialog. `report` gets whatever could not be applied.
pub fn open(
    session: Entity<Session>,
    window: &mut Window,
    cx: &mut App,
    report: impl Fn(String, &mut App) + 'static,
) {
    let settings = session.read(cx).settings.clone();
    let mut input = |value: String| cx.new(|cx| InputState::new(window, cx).default_value(value));
    let timeout = input(settings.timeout_ms.to_string());
    let proxy = input(settings.proxy.clone());
    let delay = input(settings.runner_delay_ms.to_string());
    let ca_file = input(settings.ca_file.clone());
    let form = cx.new(|_| Form {
        session,
        verify_tls: settings.verify_tls,
        cookies: settings.cookies,
        scripts: settings.scripts,
        timeout,
        proxy,
        delay,
        ca_file,
    });
    let report = std::rc::Rc::new(report);
    window.open_dialog(cx, move |dialog, _, _| {
        let (saved, report) = (form.clone(), report.clone());
        dialog.bruno("Settings").child(form.clone()).footer(
            DialogFooter::new()
                .child(
                    Button::new("cancel")
                        .ghost()
                        .label("Cancel")
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .child(
                    Button::new("save-settings")
                        .primary()
                        .label("Save")
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            let problem = saved.update(cx, |form, cx| form.apply(cx));
                            if let Some(problem) = problem {
                                report(problem, cx);
                            }
                        }),
                ),
        )
    });
}
