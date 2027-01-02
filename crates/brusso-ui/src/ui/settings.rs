//! Bruno's Preferences, in a tab: a list of sections on the left and the
//! chosen one beside it. Every change is kept as it is made.

use brusso_run::config::{ThemeChoice, ZOOM};
use gpui::{
    div, prelude::FluentBuilder as _, AppContext as _, Context, Entity, EventEmitter, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window,
};
use gpui_component::{
    button::Button,
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex, ActiveTheme as _, Disableable as _, Sizable as _,
};

use super::{
    icons::icon,
    session::Session,
    theme::{self, r},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    General,
    Themes,
    Display,
    Proxy,
    Keybindings,
    Support,
}

const SECTIONS: [(Section, &str, &str); 6] = [
    (Section::General, "settings", "General"),
    (Section::Themes, "palette", "Themes"),
    (Section::Display, "app-window", "Display"),
    (Section::Proxy, "user", "Proxy"),
    (Section::Keybindings, "keyboard", "Keybindings"),
    (Section::Support, "info-circle", "Support"),
];

/// What the keys do, in Bruno's order. The same list is bound in `ui/mod.rs`.
const KEYS: [(&str, &str); 23] = [
    ("Close Tab", "Ctrl + W"),
    ("Close All Tabs", "Ctrl + Shift + W"),
    ("Save", "Ctrl + S"),
    ("Save All Tabs", "Ctrl + Shift + S"),
    ("Reopen Last Closed Tab", "Ctrl + Shift + T"),
    ("Switch to Tab at Position", "Ctrl + 1 - Ctrl + 8"),
    ("Switch to Last Tab", "Ctrl + 9"),
    ("Switch to Previous Tab", "Ctrl + Shift + ["),
    ("Switch to Next Tab", "Ctrl + Shift + ]"),
    ("Move Tab Left", "Ctrl + ["),
    ("Move Tab Right", "Ctrl + ]"),
    ("Search Sidebar", "Ctrl + F"),
    ("Collapse Sidebar", "Ctrl + \\"),
    ("Send Request", "Ctrl + Enter"),
    ("Change Orientation", "Ctrl + J"),
    ("Prettify", "Alt + Shift + F"),
    ("Import Collection", "Ctrl + O"),
    ("Edit Environment", "Ctrl + E"),
    ("New Request", "Ctrl + N"),
    ("Global Search", "Ctrl + K"),
    ("Zoom In, Out, Reset", "Ctrl + =, Ctrl + -, Ctrl + 0"),
    ("Open in Terminal", "Ctrl + T"),
    ("Open Preferences", "Ctrl + ,"),
];

/// Asks the window to apply the theme or the zoom again.
pub struct Restyle;

pub struct Preferences {
    session: Entity<Session>,
    section: Section,
    timeout: Entity<InputState>,
    proxy: Entity<InputState>,
    delay: Entity<InputState>,
    ca_file: Entity<InputState>,
    /// Why the last change could not be applied.
    problem: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Restyle> for Preferences {}

impl Preferences {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = session.read(cx).settings.clone();
        let mut input = |value: String, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).default_value(value))
        };
        let timeout = input(settings.timeout_ms.to_string(), cx);
        let proxy = input(settings.proxy.clone(), cx);
        let delay = input(settings.runner_delay_ms.to_string(), cx);
        let ca_file = input(settings.ca_file.clone(), cx);
        // A half-typed number or address is not worth applying: leaving the
        // line or pressing Enter is.
        let subscriptions = [&timeout, &proxy, &delay, &ca_file]
            .map(|input| {
                cx.subscribe(input, |this: &mut Self, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                        this.apply(cx);
                    }
                })
            })
            .into();
        Preferences {
            session,
            section: Section::General,
            timeout,
            proxy,
            delay,
            ca_file,
            problem: None,
            _subscriptions: subscriptions,
        }
    }

    /// Stores what the lines show. Cookies and tokens start over only if a
    /// network setting changed.
    pub fn apply(&mut self, cx: &mut Context<Self>) {
        let number =
            |input: &Entity<InputState>| input.read(cx).value().trim().parse().unwrap_or(0);
        let timeout_ms = number(&self.timeout);
        let runner_delay_ms = number(&self.delay);
        let proxy = self.proxy.read(cx).value().trim().to_string();
        let ca_file = self.ca_file.read(cx).value().trim().to_string();
        self.change(cx, |settings| {
            settings.timeout_ms = timeout_ms;
            settings.runner_delay_ms = runner_delay_ms;
            settings.proxy = proxy;
            settings.ca_file = ca_file;
        });
    }

    fn change(
        &mut self,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut brusso_run::config::Settings),
    ) {
        self.problem = self.session.update(cx, |session, cx| {
            let before = session.settings.clone();
            edit(&mut session.settings);
            let settings = &session.settings;
            if *settings == before {
                return None;
            }
            if settings.verify_tls != before.verify_tls
                || settings.cookies != before.cookies
                || settings.proxy != before.proxy
                || settings.ca_file != before.ca_file
            {
                session.rebuild_client();
            }
            cx.notify();
            let saved = session.store.save_settings(&session.settings);
            session
                .client_error
                .clone()
                .or_else(|| saved.err().map(|e| format!("settings not saved: {e}")))
        });
        cx.notify();
    }

    fn check(
        &self,
        id: &'static str,
        label: &'static str,
        value: bool,
        set: fn(&mut brusso_run::config::Settings, bool),
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        Checkbox::new(id)
            .label(label)
            .checked(value)
            .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                let checked = *checked;
                this.change(cx, |settings| set(settings, checked));
            }))
    }

    fn general(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.session.read(cx).settings.clone();
        v_flex()
            .gap(r(12.))
            .child(self.check(
                "verify-tls",
                "SSL/TLS Certificate Verification",
                settings.verify_tls,
                |s, v| s.verify_tls = v,
                cx,
            ))
            .child(self.check(
                "cookies",
                "Store and send cookies automatically",
                settings.cookies,
                |s, v| s.cookies = v,
                cx,
            ))
            .child(self.check(
                "scripts",
                "Run scripts, assertions and tests",
                settings.scripts,
                |s, v| s.scripts = v,
                cx,
            ))
            .child(line("Request Timeout (ms)", &self.timeout, cx))
            .child(line(
                "Custom CA Certificate (a PEM file)",
                &self.ca_file,
                cx,
            ))
            .child(line("Runner delay between requests (ms)", &self.delay, cx))
            .child(
                h_flex()
                    .gap(r(8.))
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

    fn themes(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme::colors(cx.theme().is_dark());
        let chosen = self.session.read(cx).settings.theme;
        let choices = [
            ("theme-light", "sun", "Light", ThemeChoice::Light),
            ("theme-dark", "moon", "Dark", ThemeChoice::Dark),
            (
                "theme-system",
                "device-desktop",
                "System",
                ThemeChoice::System,
            ),
        ];
        h_flex()
            .gap(r(8.))
            .children(choices.map(|(id, name, label, choice)| {
                let active = choice == chosen;
                h_flex()
                    .id(id)
                    .px(r(12.))
                    .py(r(6.))
                    .gap(r(6.))
                    .items_center()
                    .cursor_pointer()
                    .rounded(r(6.))
                    .border_1()
                    .border_color(theme::hex(if active {
                        colors.accent
                    } else {
                        colors.border
                    }))
                    .when(active, |this| {
                        this.text_color(theme::hex(colors.accent_text))
                    })
                    .child(icon(name).size(r(16.)))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change(cx, |settings| settings.theme = choice);
                        cx.emit(Restyle);
                    }))
            }))
    }

    fn display(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let zoom = self.session.read(cx).settings.zoom;
        let step = |id: &'static str, label: &'static str, steps: i32, off: bool| {
            Button::new(id)
                .outline()
                .small()
                .label(label)
                .disabled(off)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change(cx, |settings| settings.zoom = settings.zoomed(steps));
                    cx.emit(Restyle);
                }))
        };
        v_flex().gap(r(8.)).child("Zoom").child(
            h_flex()
                .gap(r(8.))
                .items_center()
                .child(step("zoom-out", "−", -1, zoom <= ZOOM.0))
                .child(
                    div()
                        .w(r(56.))
                        .text_center()
                        .child(SharedString::from(format!("{zoom}%"))),
                )
                .child(step("zoom-in", "+", 1, zoom >= ZOOM.1))
                .child(step("zoom-reset", "Reset", 0, zoom == 100)),
        )
    }

    fn keybindings(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme::colors(cx.theme().is_dark());
        let border = theme::hex(colors.table_border);
        let row = |action: &'static str, keys: String| {
            h_flex()
                .border_b_1()
                .border_color(border)
                .child(
                    div()
                        .w(r(240.))
                        .px(r(10.))
                        .py(r(6.))
                        .border_r_1()
                        .border_color(border)
                        .child(action),
                )
                .child(div().flex_1().px(r(10.)).py(r(6.)).child(keys))
        };
        v_flex()
            .max_w(r(520.))
            .border_1()
            .border_b_0()
            .border_color(border)
            .child(
                row("Action", "Keys".to_string())
                    .bg(theme::hex(colors.sidebar))
                    .font_weight(FontWeight::MEDIUM),
            )
            .children(KEYS.map(|(action, keys)| row(action, crate::ui::keys(keys))))
    }

    fn support(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme::colors(cx.theme().is_dark());
        let link =
            |id: &'static str, name: &'static str, label: &'static str, url: &'static str| {
                h_flex()
                    .id(id)
                    .gap(r(8.))
                    .items_center()
                    .cursor_pointer()
                    .text_color(theme::hex(colors.accent_text))
                    .hover(|this| this.underline())
                    .child(icon(name).size(r(16.)))
                    .child(label)
                    .on_click(move |_, _, cx| cx.open_url(url))
            };
        v_flex()
            .gap(r(10.))
            .child(link(
                "support-docs",
                "book",
                "Documentation",
                "https://github.com/AzizovM-doder/brusso#readme",
            ))
            .child(link(
                "support-issue",
                "github",
                "Report an issue",
                "https://github.com/AzizovM-doder/brusso/issues",
            ))
            .child(concat!("Brusso v", env!("CARGO_PKG_VERSION")))
    }
}

/// A named line of text.
fn line(
    label: &'static str,
    input: &Entity<InputState>,
    cx: &mut Context<Preferences>,
) -> impl IntoElement {
    v_flex()
        .max_w(r(420.))
        .gap(r(4.))
        .child(div().text_color(cx.theme().muted_foreground).child(label))
        .child(Input::new(input).small())
}

impl Render for Preferences {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme::colors(cx.theme().is_dark());
        let section = self.section;
        let list = v_flex()
            .w(r(180.))
            .flex_shrink_0()
            .h_full()
            .p(r(12.))
            .gap(r(2.))
            .children(SECTIONS.map(|(which, name, label)| {
                let active = which == section;
                h_flex()
                    .id(label)
                    .px(r(10.))
                    .py(r(6.))
                    .gap(r(8.))
                    .items_center()
                    .cursor_pointer()
                    .rounded(r(4.))
                    .text_color(theme::hex(if active {
                        colors.foreground
                    } else {
                        colors.muted
                    }))
                    .when(active, |this| this.bg(theme::hex(colors.row_hover)))
                    .child(icon(name).size(r(16.)))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.section = which;
                        cx.notify();
                    }))
            }));
        let title = SECTIONS.iter().find(|s| s.0 == section).map_or("", |s| s.2);
        let body = match section {
            Section::General => self.general(cx).into_any_element(),
            Section::Themes => self.themes(cx).into_any_element(),
            Section::Display => self.display(cx).into_any_element(),
            Section::Proxy => v_flex()
                .gap(r(8.))
                .child(line("Proxy URL (empty: the system's)", &self.proxy, cx))
                .child(
                    div()
                        .text_color(theme::hex(colors.muted))
                        .child("A collection can set its own, under Proxy and certificates."),
                )
                .into_any_element(),
            Section::Keybindings => self.keybindings(cx).into_any_element(),
            Section::Support => self.support(cx).into_any_element(),
        };
        h_flex()
            .size_full()
            .items_start()
            .text_size(r(theme::TEXT))
            .child(list)
            .child(
                v_flex()
                    .id("preferences-body")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .p(r(12.))
                    .gap(r(12.))
                    .child(
                        div()
                            .text_size(r(theme::SMALL))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme::hex(colors.muted))
                            .child(SharedString::from(title.to_uppercase())),
                    )
                    .children(self.problem.clone().map(|problem| {
                        div()
                            .text_color(theme::variable_color(false, cx.theme().is_dark()))
                            .child(SharedString::from(problem))
                    }))
                    .child(body),
            )
    }
}
