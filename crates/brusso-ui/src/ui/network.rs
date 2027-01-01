//! The proxy and client certificates of a collection, kept in `bruno.json` or
//! `opencollection.yml`.

use crate::ui::bruno::BrunoDialog as _;
use std::path::PathBuf;

use brusso_run::network::{self, CertConfig, NetworkConfig, ProxyMode};
use gpui::{
    div, prelude::FluentBuilder as _, px, App, AppContext as _, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    dialog::DialogFooter,
    h_flex,
    input::{Input, InputState},
    v_flex, ActiveTheme as _, Selectable as _, Sizable as _, WindowExt as _,
};

use super::theme;

struct Certificate {
    domain: Entity<InputState>,
    file: Entity<InputState>,
    key: Entity<InputState>,
    passphrase: Entity<InputState>,
    pfx: bool,
    disabled: bool,
}

struct Form {
    root: PathBuf,
    mode: ProxyMode,
    protocol: Entity<InputState>,
    hostname: Entity<InputState>,
    port: Entity<InputState>,
    auth: bool,
    username: Entity<InputState>,
    password: Entity<InputState>,
    bypass: Entity<InputState>,
    certificates: Vec<Certificate>,
    problem: Option<String>,
}

fn input(
    value: &str,
    placeholder: &'static str,
    masked: bool,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    let value = value.to_string();
    cx.new(|cx| {
        let mut state = InputState::new(window, cx)
            .placeholder(placeholder)
            .masked(masked);
        state.set_value(value, window, cx);
        state
    })
}

fn certificate(config: &CertConfig, window: &mut Window, cx: &mut App) -> Certificate {
    Certificate {
        domain: input(&config.domain, "*.example.com", false, window, cx),
        file: input(&config.file, "certs/client.pem", false, window, cx),
        key: input(&config.key, "certs/client.key", false, window, cx),
        passphrase: input(&config.passphrase, "Passphrase", true, window, cx),
        pfx: config.pfx,
        disabled: config.disabled,
    }
}

impl Form {
    fn config(&self, cx: &App) -> NetworkConfig {
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_string();
        let mut config = NetworkConfig::default();
        config.proxy.mode = self.mode.clone();
        let protocol = text(&self.protocol);
        if !protocol.is_empty() {
            config.proxy.protocol = protocol;
        }
        config.proxy.hostname = text(&self.hostname);
        config.proxy.port = text(&self.port);
        config.proxy.auth = self.auth;
        config.proxy.username = text(&self.username);
        config.proxy.password = self.password.read(cx).value().to_string();
        config.proxy.bypass = text(&self.bypass);
        config.certificates = self
            .certificates
            .iter()
            .map(|c| CertConfig {
                domain: text(&c.domain),
                file: text(&c.file),
                key: if c.pfx { String::new() } else { text(&c.key) },
                pfx: c.pfx,
                passphrase: c.passphrase.read(cx).value().to_string(),
                disabled: c.disabled,
            })
            .collect();
        config
    }

    /// Returns whether the settings were written.
    fn save(&mut self, cx: &mut Context<Self>) -> bool {
        let config = self.config(cx);
        let problem = if config.proxy.mode == ProxyMode::Custom && config.proxy.hostname.is_empty()
        {
            Some("Give the proxy's host.".to_string())
        } else if config
            .certificates
            .iter()
            .any(|c| c.domain.is_empty() || c.file.is_empty() || (!c.pfx && c.key.is_empty()))
        {
            Some("Every certificate needs a domain and its files.".to_string())
        } else {
            network::save(&self.root, &config).err()
        };
        self.problem = problem;
        cx.notify();
        self.problem.is_none()
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let red = theme::status_color(500, cx.theme().is_dark());
        let field = |label: &'static str, input: &Entity<InputState>, width: f32| {
            v_flex()
                .gap_1()
                .child(div().text_xs().text_color(muted).child(label))
                .child(div().w(px(width)).child(Input::new(input).small()))
        };
        let modes = [
            (ProxyMode::Inherit, "proxy-inherit", "Use Brusso's setting"),
            (ProxyMode::Custom, "proxy-custom", "Own proxy"),
            (ProxyMode::Off, "proxy-off", "No proxy"),
        ]
        .into_iter()
        .map(|(mode, id, label)| {
            Button::new(id)
                .ghost()
                .small()
                .selected(self.mode == mode)
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.mode = mode.clone();
                    cx.notify();
                }))
        });
        let proxy = v_flex()
            .gap_2()
            .child("Proxy")
            .child(h_flex().gap_1().children(modes.collect::<Vec<_>>()))
            .when(self.mode == ProxyMode::Custom, |this| {
                this.child(
                    h_flex()
                        .gap_2()
                        .child(field("Protocol", &self.protocol, 90.))
                        .child(field("Host", &self.hostname, 260.))
                        .child(field("Port", &self.port, 90.))
                        .child(field("Skip hosts", &self.bypass, 250.)),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_end()
                        .child(
                            Checkbox::new("proxy-auth")
                                .label("Sign in to the proxy")
                                .checked(self.auth)
                                .on_click(cx.listener(|this, on: &bool, _, cx| {
                                    this.auth = *on;
                                    cx.notify();
                                })),
                        )
                        .when(self.auth, |row| {
                            row.child(field("User", &self.username, 200.)).child(field(
                                "Password",
                                &self.password,
                                200.,
                            ))
                        }),
                )
            });
        let rows = self.certificates.iter().enumerate().map(|(index, c)| {
            v_flex()
                .gap_1()
                .py_2()
                .border_b_1()
                .border_color(border)
                .child(
                    h_flex()
                        .gap_2()
                        .items_end()
                        .child(field("Domain", &c.domain, 260.))
                        .child(
                            Button::new(("cert-pem", index))
                                .ghost()
                                .small()
                                .selected(!c.pfx)
                                .label("PEM")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.certificates[index].pfx = false;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new(("cert-pfx", index))
                                .ghost()
                                .small()
                                .selected(c.pfx)
                                .label("PFX")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.certificates[index].pfx = true;
                                    cx.notify();
                                })),
                        )
                        .child(div().flex_1())
                        .child(
                            Button::new(("cert-remove", index))
                                .ghost()
                                .small()
                                .label("Remove")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.certificates.remove(index);
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(field(
                            if c.pfx {
                                "PFX file"
                            } else {
                                "Certificate file"
                            },
                            &c.file,
                            260.,
                        ))
                        .when(!c.pfx, |row| row.child(field("Key file", &c.key, 260.)))
                        .child(field("Passphrase", &c.passphrase, 180.)),
                )
        });
        v_flex()
            .gap_3()
            .child(proxy)
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child("Client certificates")
                    .child(
                        Button::new("cert-add")
                            .outline()
                            .small()
                            .label("Add certificate")
                            .on_click(cx.listener(|this, _, window, cx| {
                                let new = certificate(&CertConfig::default(), window, cx);
                                this.certificates.push(new);
                                cx.notify();
                            })),
                    ),
            )
            .child(
                v_flex()
                    .id("certificates")
                    .max_h(px(260.))
                    .overflow_y_scroll()
                    .children(rows.collect::<Vec<_>>()),
            )
            .child(div().text_xs().text_color(muted).child(
                "Kept as plain text in the collection; use {{variables}} for secrets. \
                 Paths are relative to the collection. HTTP requests only.",
            ))
            .children(
                self.problem
                    .clone()
                    .map(|p| div().text_color(red).child(SharedString::from(p))),
            )
    }
}

pub fn open(root: PathBuf, window: &mut Window, cx: &mut App) {
    let config = network::read(&root);
    let proxy = &config.proxy;
    let protocol = input(&proxy.protocol, "http", false, window, cx);
    let hostname = input(&proxy.hostname, "proxy.example.com", false, window, cx);
    let port = input(&proxy.port, "8080", false, window, cx);
    let username = input(&proxy.username, "", false, window, cx);
    let password = input(&proxy.password, "", true, window, cx);
    let bypass = input(&proxy.bypass, "localhost,.internal", false, window, cx);
    let certificates = config
        .certificates
        .iter()
        .map(|c| certificate(c, window, cx))
        .collect();
    let view = cx.new(|_| Form {
        root,
        mode: proxy.mode.clone(),
        protocol,
        hostname,
        port,
        auth: proxy.auth,
        username,
        password,
        bypass,
        certificates,
        problem: None,
    });
    window.open_dialog(cx, move |dialog, _, _| {
        let form = view.clone();
        dialog
            .bruno("Proxy and certificates")
            .w(px(800.))
            .child(view.clone())
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("close")
                            .ghost()
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("save-network")
                            .primary()
                            .label("Save")
                            .on_click(move |_, window, cx| {
                                if form.update(cx, |form, cx| form.save(cx)) {
                                    window.close_dialog(cx);
                                }
                            }),
                    ),
            )
    });
}
