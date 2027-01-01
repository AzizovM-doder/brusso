//! Bruno's Dev Tools, under the window: the console and the requests that
//! went out.

use gpui::{
    div, prelude::FluentBuilder as _, Context, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::DropdownMenu as _,
    v_flex, ActiveTheme as _, Sizable as _,
};

use super::BrussoApp;
use crate::{
    response,
    ui::{
        bruno,
        icons::icon,
        theme::{self, r},
        trace::{clock, Exchange},
    },
};

/// The console's kinds of line, in the order of its filter.
pub(super) const LEVELS: [&str; 5] = ["info", "warn", "error", "debug", "log"];

#[derive(Default)]
pub(super) struct DevTools {
    pub open: bool,
    network: bool,
    /// Levels the console leaves out.
    hidden: [bool; LEVELS.len()],
    /// The request whose details are shown.
    selected: Option<usize>,
}

impl BrussoApp {
    pub(super) fn toggle_devtools(&mut self, cx: &mut Context<Self>) {
        self.devtools.open = !self.devtools.open;
        cx.notify();
    }

    pub(super) fn devtools_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme::colors(cx.theme().is_dark());
        let border = theme::hex(colors.border);
        let muted = theme::hex(colors.muted);
        let accent = theme::hex(colors.accent);

        let tab = |id: &'static str, name: &'static str, label: &'static str, network: bool| {
            let active = self.devtools.network == network;
            h_flex()
                .id(id)
                .h_full()
                .px(r(8.))
                .gap(r(6.))
                .items_center()
                .cursor_pointer()
                .border_b_2()
                .border_color(gpui::transparent_black())
                .text_color(muted)
                .when(active, |this| this.text_color(accent).border_color(accent))
                .child(icon(name).size(r(14.)))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.devtools.network = network;
                    cx.notify();
                }))
        };
        let tabs = h_flex()
            .h_full()
            .gap(r(2.))
            .child(tab("dev-console", "terminal-2", "Console", false))
            .child(tab("dev-network", "network", "Network", true));

        let filter = (!self.devtools.network).then(|| {
            let view = cx.entity();
            let hidden = self.devtools.hidden;
            bruno::action_small("dev-filter", "filter")
                .tooltip("Filter logs by type")
                .dropdown_menu(move |mut menu, _, _| {
                    for (index, level) in LEVELS.into_iter().enumerate() {
                        let this = view.clone();
                        menu = menu.item(bruno::choice(level, !hidden[index]).on_click(
                            move |_, _, cx| {
                                this.update(cx, |this, cx| {
                                    this.devtools.hidden[index] = !this.devtools.hidden[index];
                                    cx.notify();
                                })
                            },
                        ));
                    }
                    menu
                })
        });
        let controls = h_flex()
            .gap(r(4.))
            .items_center()
            .children(filter)
            .child(
                bruno::action_small("dev-clear", "trash")
                    .tooltip("Clear")
                    .on_click(cx.listener(|this, _, _, cx| {
                        let network = this.devtools.network;
                        this.devtools.selected = None;
                        this.session.update(cx, |session, _| {
                            if network {
                                session.trace.network.clear();
                            } else {
                                session.trace.console.clear();
                            }
                        });
                        cx.notify();
                    })),
            )
            .child(
                bruno::action_small("dev-close", "x")
                    .tooltip("Close Dev Tools")
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_devtools(cx))),
            );

        v_flex()
            .size_full()
            .border_t_1()
            .border_color(border)
            .text_size(r(theme::SMALL))
            .text_color(theme::hex(colors.foreground))
            .child(
                h_flex()
                    .h(r(30.))
                    .flex_shrink_0()
                    .px(r(8.))
                    .justify_between()
                    .items_center()
                    .bg(theme::hex(colors.sidebar))
                    .border_b_1()
                    .border_color(border)
                    .child(tabs)
                    .child(controls),
            )
            .child(if self.devtools.network {
                self.network_log(cx).into_any_element()
            } else {
                self.console_log(cx).into_any_element()
            })
    }

    fn console_log(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = cx.theme().is_dark();
        let colors = theme::colors(dark);
        let muted = theme::hex(colors.muted);
        let mono = cx.theme().mono_font_family.clone();
        let session = self.session.read(cx);
        let lines: Vec<_> = session
            .trace
            .console
            .iter()
            .filter(|line| {
                let level = LEVELS.iter().position(|l| *l == line.level).unwrap_or(4);
                !self.devtools.hidden[level]
            })
            .collect();
        if lines.is_empty() {
            return nothing(
                "terminal-2",
                "No logs to display",
                "Logs will appear here as your application runs",
                muted,
            )
            .into_any_element();
        }
        v_flex()
            .id("dev-console-lines")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .children(lines.into_iter().rev().map(|line| {
                let color = match line.level.as_str() {
                    "error" => theme::variable_color(false, dark),
                    "warn" => theme::hex(colors.accent_text),
                    _ => theme::hex(colors.foreground),
                };
                let sign = match line.level.as_str() {
                    "error" => "circle-x",
                    "warn" => "alert-triangle",
                    "debug" => "bug",
                    "info" => "info-circle",
                    _ => "chevron-right",
                };
                h_flex()
                    .items_start()
                    .px(r(16.))
                    .py(r(4.))
                    .gap(r(8.))
                    .border_b_1()
                    .border_color(theme::hex(colors.table_border))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(muted)
                            .child(clock(line.time)),
                    )
                    .child(icon(sign).size(r(14.)).flex_shrink_0().text_color(color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(mono.clone())
                            .text_color(color)
                            .child(SharedString::from(line.text.clone())),
                    )
            }))
            .into_any_element()
    }

    fn network_log(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = cx.theme().is_dark();
        let colors = theme::colors(dark);
        let muted = theme::hex(colors.muted);
        let line = theme::hex(colors.table_border);
        let view = cx.entity();
        // Taken out, so that the rows below may borrow the context again.
        let picked = self
            .devtools
            .selected
            .and_then(|i| self.session.read(cx).trace.network.get(i))
            .cloned();
        let details = picked.map(|sent| self.details_of(&sent, cx).into_any_element());
        let session = self.session.read(cx);
        let requests = &session.trace.network;
        if requests.is_empty() {
            return nothing(
                "network",
                "No network requests",
                "Requests you send appear here",
                muted,
            )
            .into_any_element();
        }
        let cell = |width: f32| div().w(r(width)).flex_shrink_0().px(r(8.)).truncate();
        let wide = || div().flex_1().min_w_0().px(r(8.)).truncate();
        let head = h_flex()
            .h(r(26.))
            .flex_shrink_0()
            .items_center()
            .border_b_1()
            .border_color(line)
            .bg(theme::hex(colors.sidebar))
            .text_color(muted)
            .font_weight(FontWeight::MEDIUM)
            .child(cell(80.).child("Method"))
            .child(cell(60.).child("Status"))
            .child(cell(160.).child("Domain"))
            .child(wide().child("Path"))
            .child(cell(100.).child("Time"))
            .child(cell(80.).child("Duration"))
            .child(cell(80.).child("Size"));
        let selected = self.devtools.selected.filter(|i| *i < requests.len());
        let rows = requests.iter().enumerate().rev().map(|(index, sent)| {
            let (domain, path) = split(&sent.url);
            h_flex()
                .id(("dev-request", index))
                .h(r(26.))
                .flex_shrink_0()
                .items_center()
                .cursor_pointer()
                .border_b_1()
                .border_color(line)
                .hover(|this| this.bg(theme::hex(colors.row_hover)))
                .when(selected == Some(index), |this| {
                    this.bg(theme::hex(colors.row_hover))
                })
                .child(
                    cell(80.)
                        .text_color(theme::method_color(&sent.method, dark))
                        .child(sent.method.clone()),
                )
                .child(
                    cell(60.)
                        .text_color(theme::variable_color(
                            sent.status.is_some_and(|s| s < 300),
                            dark,
                        ))
                        .child(
                            sent.status
                                .map_or_else(|| "ERR".to_string(), |s| s.to_string()),
                        ),
                )
                .child(cell(160.).child(domain))
                .child(wide().child(path))
                .child(cell(100.).child(clock(sent.time)))
                .child(
                    cell(80.).child(
                        sent.millis
                            .map_or_else(String::new, response::format_duration),
                    ),
                )
                .child(cell(80.).child(sent.size.map_or_else(String::new, response::format_size)))
                .on_click({
                    let view = view.clone();
                    move |_, _, cx| {
                        view.update(cx, |this, cx| {
                            this.devtools.selected = Some(index);
                            cx.notify();
                        })
                    }
                })
        });
        let table = v_flex().flex_1().min_w_0().h_full().child(head).child(
            v_flex()
                .id("dev-requests")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .children(rows.collect::<Vec<_>>()),
        );
        h_flex()
            .flex_1()
            .min_h_0()
            .items_start()
            .child(table)
            .children(details)
            .into_any_element()
    }

    fn details_of(&self, sent: &Exchange, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = theme::colors(cx.theme().is_dark());
        let muted = theme::hex(colors.muted);
        let mono = cx.theme().mono_font_family.clone();
        let title = |text: &'static str| {
            div()
                .pt(r(8.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(text)
        };
        let headers =
            |list: &[(String, String)]| {
                v_flex().children(list.iter().map(|(name, value)| {
                    div().child(SharedString::from(format!("{name}: {value}")))
                }))
            };
        let body = |text: &str| {
            v_flex().font_family(mono.clone()).children(
                text.lines()
                    .take(400)
                    .map(|line| div().child(SharedString::from(line.to_string()))),
            )
        };
        v_flex()
            .w(r(400.))
            .h_full()
            .flex_shrink_0()
            .border_l_1()
            .border_color(theme::hex(colors.border))
            .child(
                h_flex()
                    .h(r(26.))
                    .flex_shrink_0()
                    .px(r(8.))
                    .justify_between()
                    .items_center()
                    .border_b_1()
                    .border_color(theme::hex(colors.table_border))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child("Request details"),
                    )
                    .child(
                        Button::new("dev-details-close")
                            .ghost()
                            .xsmall()
                            .child(icon("x").size(r(14.)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.devtools.selected = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                v_flex()
                    .id("dev-details")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(r(12.))
                    .pb(r(12.))
                    .gap(r(2.))
                    .child(title("General"))
                    .child(SharedString::from(format!("{} {}", sent.method, sent.url)))
                    .children(sent.status.map(|status| {
                        div()
                            .text_color(muted)
                            .child(format!("{status} {}", sent.status_text))
                    }))
                    .child(title("Request headers"))
                    .child(headers(&sent.request_headers))
                    .when(!sent.request_body.is_empty(), |this| {
                        this.child(title("Request body"))
                            .child(body(&sent.request_body))
                    })
                    .child(title("Response headers"))
                    .child(headers(&sent.response_headers))
                    .when(!sent.response_body.is_empty(), |this| {
                        this.child(title("Response body"))
                            .child(body(&sent.response_body))
                    }),
            )
    }
}

fn nothing(
    name: &'static str,
    title: &'static str,
    text: &'static str,
    muted: gpui::Hsla,
) -> impl IntoElement {
    v_flex()
        .flex_1()
        .min_h_0()
        .items_center()
        .justify_center()
        .gap(r(6.))
        .text_color(muted)
        .child(icon(name).size(r(48.)))
        .child(div().font_weight(FontWeight::MEDIUM).child(title))
        .child(text)
}

/// A URL as the host and the rest.
fn split(url: &str) -> (String, String) {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    match rest.find(['/', '?']) {
        Some(at) => (rest[..at].to_string(), rest[at..].to_string()),
        None => (rest.to_string(), "/".to_string()),
    }
}
