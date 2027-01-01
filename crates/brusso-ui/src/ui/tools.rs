//! The history, cookie and search windows.

use crate::ui::bruno::BrunoDialog as _;
use std::{path::PathBuf, rc::Rc};

use brusso_run::{
    collection::{self, Collection, Item},
    examples::{self, Example},
};
use gpui::{
    div, prelude::FluentBuilder as _, px, App, AppContext as _, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    h_flex,
    input::{Editor, EditorState, Input, InputEvent, InputState},
    v_flex, ActiveTheme as _, Sizable as _, WindowExt as _,
};

use super::{session::Session, theme};

/// Opens the request file the user picked in one of these windows.
pub type Open = Rc<dyn Fn(PathBuf, PathBuf, &mut Window, &mut App)>;

fn close_button() -> Button {
    Button::new("close")
        .ghost()
        .label("Close")
        .on_click(|_, window, cx| window.close_dialog(cx))
}

/// "5 min ago".
fn ago(time: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default();
    match now.saturating_sub(time) {
        0..=59 => "just now".to_string(),
        s @ 60..=3599 => format!("{} min ago", s / 60),
        s @ 3600..=86399 => format!("{} h ago", s / 3600),
        s => format!("{} d ago", s / 86400),
    }
}

struct History {
    session: Entity<Session>,
    open: Open,
}

impl Render for History {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let hover = cx.theme().accent;
        let dark = cx.theme().is_dark();
        let entries = self.session.read(cx).history.clone();
        v_flex()
            .id("history")
            .max_h(px(420.))
            .overflow_y_scroll()
            .when(entries.is_empty(), |list| {
                list.child(div().text_color(muted).child("Nothing has been sent yet."))
            })
            .children(entries.into_iter().enumerate().map(|(index, entry)| {
                let (status, color) = match entry.status {
                    Some(status) => (status.to_string(), theme::status_color(status, dark)),
                    None => ("failed".to_string(), theme::status_color(500, dark)),
                };
                let open = self.open.clone();
                h_flex()
                    .id(("sent", index))
                    .gap_2()
                    .px_1()
                    .py_1()
                    .rounded_md()
                    .hover(move |row| row.bg(hover))
                    .child(
                        div()
                            .w(px(52.))
                            .text_xs()
                            .text_color(theme::method_color(&entry.method, dark))
                            .child(entry.method.clone()),
                    )
                    .child(div().w(px(48.)).text_color(color).child(status))
                    .child(div().flex_1().truncate().child(entry.url.clone()))
                    .child(div().text_xs().text_color(muted).child(ago(entry.time)))
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        open(entry.collection.clone(), entry.request.clone(), window, cx);
                    })
            }))
    }
}

pub fn history(session: Entity<Session>, open: Open, window: &mut Window, cx: &mut App) {
    let view = cx.new(|_| History {
        session: session.clone(),
        open,
    });
    window.open_dialog(cx, move |dialog, _, _| {
        let (session, view_) = (session.clone(), view.clone());
        dialog
            .bruno("History")
            .w(px(760.))
            .child(view.clone())
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("clear-history")
                            .outline()
                            .label("Clear history")
                            .on_click(move |_, _, cx| {
                                session.update(cx, |session, _| session.clear_history());
                                view_.update(cx, |_, cx| cx.notify());
                            }),
                    )
                    .child(close_button()),
            )
    });
}

struct CookieManager {
    session: Entity<Session>,
    url: Entity<InputState>,
    line: Entity<InputState>,
    problem: Option<String>,
}

impl CookieManager {
    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.url.read(cx).value().trim().to_string();
        let line = self.line.read(cx).value().trim().to_string();
        let added = self.session.update(cx, |session, _| {
            let added = session.cookies.set(&url, &line);
            session.save_cookies();
            added
        });
        match added {
            Ok(()) => {
                self.problem = None;
                self.line
                    .update(cx, |input, cx| input.set_value("", window, cx));
            }
            Err(error) => self.problem = Some(format!("Not added: {error}")),
        }
        cx.notify();
    }
}

impl Render for CookieManager {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let red = theme::status_color(500, cx.theme().is_dark());
        let list = self.session.read(cx).cookies.list();
        let rows = v_flex()
            .id("cookies")
            .max_h(px(280.))
            .overflow_y_scroll()
            .when(list.is_empty(), |rows| {
                rows.child(div().text_color(muted).child("No cookies."))
            })
            .children(list.into_iter().enumerate().map(|(index, cookie)| {
                let mut about = format!("{}{}", cookie.domain, cookie.path);
                for (on, word) in [
                    (cookie.secure, "Secure"),
                    (cookie.http_only, "HttpOnly"),
                    (cookie.session, "until closed"),
                ] {
                    if on {
                        about.push_str(" · ");
                        about.push_str(word);
                    }
                }
                let session = self.session.clone();
                h_flex()
                    .gap_2()
                    .py_0p5()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .child(format!("{}={}", cookie.name, cookie.value)),
                            )
                            .child(div().text_xs().text_color(muted).child(about)),
                    )
                    .child(
                        Button::new(("remove-cookie", index))
                            .ghost()
                            .xsmall()
                            .label("Remove")
                            .on_click(cx.listener(move |_, _, _, cx| {
                                session.update(cx, |session, _| {
                                    session.cookies.remove(
                                        &cookie.domain,
                                        &cookie.path,
                                        &cookie.name,
                                    );
                                    session.save_cookies();
                                });
                                cx.notify();
                            })),
                    )
            }));
        v_flex()
            .gap_2()
            .child(rows)
            .child(div().text_color(muted).child("Add a cookie"))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().w(px(260.)).child(Input::new(&self.url).small()))
                    .child(div().flex_1().child(Input::new(&self.line).small()))
                    .child(
                        Button::new("add-cookie")
                            .outline()
                            .small()
                            .label("Add")
                            .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                    ),
            )
            .children(
                self.problem
                    .clone()
                    .map(|problem| div().text_color(red).child(SharedString::from(problem))),
            )
    }
}

pub fn cookies(session: Entity<Session>, window: &mut Window, cx: &mut App) {
    let url = cx.new(|cx| InputState::new(window, cx).placeholder("https://api.example.com/"));
    let line =
        cx.new(|cx| InputState::new(window, cx).placeholder("name=value; Path=/; Max-Age=3600"));
    let view = cx.new(|_| CookieManager {
        session: session.clone(),
        url,
        line,
        problem: None,
    });
    window.open_dialog(cx, move |dialog, _, _| {
        let (session, view_) = (session.clone(), view.clone());
        dialog
            .bruno("Cookies")
            .w(px(760.))
            .child(view.clone())
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("clear-all-cookies")
                            .outline()
                            .label("Remove all")
                            .on_click(move |_, _, cx| {
                                session.update(cx, |session, _| {
                                    session.cookies.clear();
                                    session.save_cookies();
                                });
                                view_.update(cx, |_, cx| cx.notify());
                            }),
                    )
                    .child(close_button()),
            )
    });
}

struct Examples {
    path: PathBuf,
    list: Vec<Example>,
    selected: usize,
    body: Entity<EditorState>,
    changed: Rc<dyn Fn(&mut App)>,
    problem: Option<String>,
}

impl Examples {
    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match examples::list(&self.path) {
            Ok(list) => self.list = list,
            Err(error) => self.problem = Some(error),
        }
        let selected = self.selected.min(self.list.len().saturating_sub(1));
        self.select(selected, window, cx);
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = index;
        let (language, body) = match self.list.get(index) {
            Some(example) => (
                match example.body_type.as_str() {
                    "json" => "json",
                    "html" | "xml" => "html",
                    _ => "text",
                },
                example.body.clone(),
            ),
            None => ("text", String::new()),
        };
        self.body.update(cx, |editor, cx| {
            editor.set_highlighter(language, cx);
            editor.set_value(body, window, cx);
        });
        cx.notify();
    }

    fn remove(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        match examples::remove(&self.path, index) {
            Ok(()) => {
                self.problem = None;
                (self.changed)(cx);
            }
            Err(error) => self.problem = Some(error),
        }
        self.read(window, cx);
    }
}

impl Render for Examples {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let dark = cx.theme().is_dark();
        let hover = cx.theme().accent;
        let red = theme::status_color(500, dark);
        if self.list.is_empty() {
            return v_flex()
                .child(div().text_color(muted).child(
                    "No examples yet. Send the request, then choose \
                     “Save response as example…” from the response menu.",
                ))
                .children(
                    self.problem
                        .clone()
                        .map(|p| div().text_color(red).child(SharedString::from(p))),
                );
        }
        let rows = v_flex()
            .id("examples")
            .max_h(px(160.))
            .overflow_y_scroll()
            .children(self.list.iter().enumerate().map(|(index, example)| {
                h_flex()
                    .id(("example", index))
                    .gap_2()
                    .px_1()
                    .py_0p5()
                    .rounded_md()
                    .when(index == self.selected, |row| row.bg(hover))
                    .child(
                        div()
                            .w(px(40.))
                            .text_color(theme::status_color(example.status, dark))
                            .child(example.status.to_string()),
                    )
                    .child(div().flex_1().truncate().child(example.name.clone()))
                    .child(
                        Button::new(("remove-example", index))
                            .ghost()
                            .xsmall()
                            .label("Remove")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.remove(index, window, cx);
                            })),
                    )
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.select(index, window, cx)),
                    )
            }));
        v_flex()
            .gap_2()
            .child(rows)
            .child(Editor::new(&self.body).readonly(true).h(px(260.)))
            .children(
                self.problem
                    .clone()
                    .map(|p| div().text_color(red).child(SharedString::from(p))),
            )
    }
}

/// The responses kept in the request file. `changed` runs after one is removed.
pub fn examples(path: PathBuf, changed: Rc<dyn Fn(&mut App)>, window: &mut Window, cx: &mut App) {
    let body = cx.new(|cx| EditorState::new(window, cx).language("json"));
    let view = cx.new(|cx| {
        let mut view = Examples {
            path,
            list: Vec::new(),
            selected: 0,
            body,
            changed,
            problem: None,
        };
        view.read(window, cx);
        view
    });
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .bruno("Response examples")
            .w(px(760.))
            .child(view.clone())
            .footer(DialogFooter::new().child(close_button()))
    });
}

/// A request the search can find.
#[derive(Clone)]
struct Found {
    method: String,
    name: String,
    /// The folders above it.
    place: String,
    url: String,
    path: PathBuf,
    /// The collection it is in.
    root: PathBuf,
}

fn gather(root: &std::path::Path, items: &[Item], place: &str, out: &mut Vec<Found>) {
    for item in items {
        match item {
            Item::Folder(folder) => {
                let place = if place.is_empty() {
                    folder.name.clone()
                } else {
                    format!("{place} / {}", folder.name)
                };
                gather(root, &folder.items, &place, out);
            }
            Item::Request(request) => {
                let url = collection::read_document(&request.path)
                    .ok()
                    .map(|doc| {
                        doc.url()
                            .unwrap_or_else(|| brusso_run::protocols::url(&doc))
                            .to_string()
                    })
                    .unwrap_or_default();
                out.push(Found {
                    method: request
                        .method
                        .clone()
                        .or_else(|| request.protocol.clone())
                        .unwrap_or_default(),
                    name: request.name.clone(),
                    place: place.to_string(),
                    url,
                    path: request.path.clone(),
                    root: root.to_path_buf(),
                });
            }
        }
    }
}

/// Every word of `query` must be somewhere in the request.
fn matches(found: &Found, query: &str) -> bool {
    let text = format!(
        "{} {} {} {}",
        found.method, found.name, found.place, found.url
    )
    .to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|word| text.contains(word))
}

struct Search {
    all: Vec<Found>,
    query: Entity<InputState>,
    open: Open,
}

impl Search {
    fn found(&self, cx: &App) -> Vec<Found> {
        let query = self.query.read(cx).value();
        self.all
            .iter()
            .filter(|f| matches(f, &query))
            .take(50)
            .cloned()
            .collect()
    }
}

impl Render for Search {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let hover = cx.theme().accent;
        let dark = cx.theme().is_dark();
        let found = self.found(cx);
        let rows = v_flex()
            .id("found")
            .max_h(px(360.))
            .overflow_y_scroll()
            .when(found.is_empty(), |rows| {
                rows.child(div().text_color(muted).child("No request matches."))
            })
            .children(found.into_iter().enumerate().map(|(index, found)| {
                let (open, root, path) =
                    (self.open.clone(), found.root.clone(), found.path.clone());
                h_flex()
                    .id(("result", index))
                    .gap_2()
                    .px_1()
                    .py_1()
                    .rounded_md()
                    // Enter opens the first one.
                    .when(index == 0, |row| row.bg(hover.opacity(0.6)))
                    .hover(move |row| row.bg(hover))
                    .child(
                        div()
                            .w(px(52.))
                            .text_xs()
                            .text_color(theme::method_color(&found.method, dark))
                            .child(found.method.clone()),
                    )
                    .child(div().child(found.name.clone()))
                    .child(div().text_xs().text_color(muted).child(found.place.clone()))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_xs()
                            .text_color(muted)
                            .child(found.url.clone()),
                    )
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        open(root.clone(), path.clone(), window, cx);
                    })
            }));
        v_flex().gap_2().child(Input::new(&self.query)).child(rows)
    }
}

/// Finds a request in any of the collections (Ctrl+K).
pub fn search(collections: &[Collection], open: Open, window: &mut Window, cx: &mut App) {
    let mut all = Vec::new();
    for collection in collections {
        // With several collections, each line says which one it is in.
        let place = if collections.len() > 1 {
            collection.name.as_str()
        } else {
            ""
        };
        gather(&collection.root, &collection.items, place, &mut all);
    }
    let query = cx.new(|cx| InputState::new(window, cx).placeholder("Name, method, folder or URL"));
    let view = cx.new(|cx| {
        cx.subscribe_in(
            &query,
            window,
            |this: &mut Search, _, event, window, cx| match event {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } if window.has_active_dialog(cx) => {
                    if let Some(first) = this.found(cx).first() {
                        let (root, path) = (first.root.clone(), first.path.clone());
                        window.close_dialog(cx);
                        (this.open)(root, path, window, cx);
                    }
                }
                _ => {}
            },
        )
        .detach();
        Search {
            all,
            query: query.clone(),
            open,
        }
    });
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.bruno("Search").w(px(760.)).child(view.clone())
    });
    query.update(cx, |input, cx| input.focus(window, cx));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_has_to_match() {
        let found = Found {
            method: "GET".into(),
            name: "Get users".into(),
            place: "Users".into(),
            url: "{{baseUrl}}/users".into(),
            path: PathBuf::new(),
            root: PathBuf::new(),
        };
        assert!(matches(&found, ""));
        assert!(matches(&found, "get base"));
        assert!(!matches(&found, "get posts"));
    }
}
