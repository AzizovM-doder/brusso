//! Bruno's form-data table: text and file fields.

use std::path::{Path, PathBuf};

use brusso_bru::{Entry, MultipartField, PartValue};
use gpui::{
    div, prelude::FluentBuilder as _, px, AppContext as _, Context, Entity, EventEmitter,
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Render,
    Styled as _, Subscription, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex, ActiveTheme as _, IconName, Sizable as _,
};

use super::rows::RowsChanged;
use crate::draft::MultipartRow;

pub struct MultipartEditor {
    rows: Vec<Row>,
    /// Picked files inside it are stored relative to it, as Bruno does.
    collection: Option<PathBuf>,
    next_id: usize,
    /// Why the last pick added nothing.
    message: Option<String>,
}

struct Row {
    /// Stays the same while other rows are added and removed.
    id: usize,
    original: Option<Entry>,
    /// The value holds file paths separated by `|`.
    file: bool,
    enabled: bool,
    name: Entity<InputState>,
    value: Entity<InputState>,
    content_type: Entity<InputState>,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<RowsChanged> for MultipartEditor {}

fn paths(text: &str) -> Vec<String> {
    text.split('|')
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect()
}

/// How a picked file is written into the request.
fn stored(file: &Path, collection: Option<&Path>) -> Option<String> {
    let inside = collection.and_then(|folder| file.strip_prefix(folder).ok());
    let text = inside.unwrap_or(file).to_str()?;
    // `|` separates paths and a line break would change the value.
    (!text.contains(['|', '\n', '\r'])).then(|| text.to_string())
}

impl MultipartEditor {
    pub fn new(
        collection: Option<PathBuf>,
        rows: Vec<MultipartRow>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = MultipartEditor {
            rows: Vec::new(),
            collection,
            next_id: 0,
            message: None,
        };
        for data in rows {
            let row = this.row(data, window, cx);
            this.rows.push(row);
        }
        this
    }

    fn row(&mut self, data: MultipartRow, window: &mut Window, cx: &mut Context<Self>) -> Row {
        let MultipartRow { original, field } = data;
        let (file, value) = match field.value {
            PartValue::Text(text) => (false, text),
            PartValue::Files(paths) => (true, paths.join("|")),
        };
        let mut input = |placeholder: &'static str, value: String| {
            let state = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(value)
            });
            let subscription = cx.subscribe(&state, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.emit(RowsChanged);
                }
            });
            (state, subscription)
        };
        let (name, on_name) = input("Name", field.name);
        let (value, on_value) = input(if file { "File path" } else { "Value" }, value);
        let (content_type, on_type) = input("Auto", field.content_type.unwrap_or_default());
        self.next_id += 1;
        Row {
            id: self.next_id,
            original,
            file,
            enabled: field.enabled,
            name,
            value,
            content_type,
            _subscriptions: [on_name, on_value, on_type],
        }
    }

    pub fn values(&self, cx: &gpui::App) -> Vec<MultipartRow> {
        self.rows
            .iter()
            .map(|row| {
                let value = row.value.read(cx).value().to_string();
                let content_type = row.content_type.read(cx).value().trim().to_string();
                MultipartRow {
                    original: row.original.clone(),
                    field: MultipartField {
                        name: row.name.read(cx).value().to_string(),
                        value: if row.file {
                            PartValue::Files(paths(&value))
                        } else {
                            PartValue::Text(value)
                        },
                        content_type: (!content_type.is_empty()).then_some(content_type),
                        enabled: row.enabled,
                    },
                }
            })
            .collect()
    }

    fn add(&mut self, value: PartValue, window: &mut Window, cx: &mut Context<Self>) {
        let data = MultipartRow {
            original: None,
            field: MultipartField {
                name: String::new(),
                value,
                content_type: None,
                enabled: true,
            },
        };
        let row = self.row(data, window, cx);
        self.rows.push(row);
        cx.notify();
    }

    /// Changes a text field into a file field and back. The value is cleared:
    /// text is not a path.
    fn toggle_kind(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.rows.iter_mut().find(|r| r.id == id) else {
            return;
        };
        row.file = !row.file;
        let placeholder = if row.file { "File path" } else { "Value" };
        row.value.update(cx, |input, cx| {
            input.set_placeholder(placeholder, window, cx);
            input.set_value("", window, cx);
        });
        cx.emit(RowsChanged);
        cx.notify();
    }

    /// Asks for files and adds them to the row's paths.
    fn browse(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.message = None;
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            // Fails only if the window is gone.
            let _ = this.update_in(cx, |this, window, cx| match picked {
                Ok(Ok(Some(files))) => this.add_files(id, &files, window, cx),
                Ok(Ok(None)) => {}
                _ => {
                    this.message = Some(
                        "The file picker is not available; type the path instead.".to_string(),
                    );
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn add_files(
        &mut self,
        id: usize,
        files: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.rows.iter().find(|r| r.id == id && r.file) else {
            return;
        };
        let mut all = paths(&row.value.read(cx).value());
        for file in files {
            match stored(file, self.collection.as_deref()) {
                Some(path) if !all.contains(&path) => all.push(path),
                Some(_) => {}
                None => {
                    self.message = Some(format!(
                        "Not added, the name has `|`, a line break or is not UTF-8: {}",
                        file.display()
                    ));
                }
            }
        }
        row.value
            .update(cx, |input, cx| input.set_value(all.join("|"), window, cx));
        cx.emit(RowsChanged);
        cx.notify();
    }
}

impl Render for MultipartEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let header = h_flex()
            .gap_2()
            .pb_1()
            .text_color(muted)
            .border_b_1()
            .border_color(border)
            .child(div().w(px(20.)))
            .child(div().flex_1().child("Name"))
            .child(div().w(px(44.)).child("Type"))
            .child(div().flex_1().child("Value"))
            .child(div().w(px(24.)));

        let rows = self.rows.iter().map(|row| {
            let id = row.id;
            let first = h_flex()
                .gap_2()
                .items_center()
                .child(
                    div().w(px(20.)).child(
                        Checkbox::new(("part-enabled", id))
                            .checked(row.enabled)
                            .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                                if let Some(row) = this.rows.iter_mut().find(|r| r.id == id) {
                                    row.enabled = *checked;
                                    cx.emit(RowsChanged);
                                    cx.notify();
                                }
                            })),
                    ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&row.name).small()),
                )
                .child(
                    div().w(px(44.)).child(
                        Button::new(("part-kind", id))
                            .outline()
                            .xsmall()
                            .label(if row.file { "File" } else { "Text" })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.toggle_kind(id, window, cx)
                            })),
                    ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&row.value).small()),
                )
                .child(
                    div().w(px(24.)).child(
                        Button::new(("part-remove", id))
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.rows.retain(|r| r.id != id);
                                cx.emit(RowsChanged);
                                cx.notify();
                            })),
                    ),
                );
            let second = h_flex()
                .gap_2()
                .pl(px(28.))
                .items_center()
                .child(div().text_color(muted).child("Content-Type"))
                .child(
                    div()
                        .w(px(170.))
                        .child(Input::new(&row.content_type).xsmall()),
                )
                .when(row.file, |this| {
                    this.child(
                        Button::new(("part-browse", id))
                            .outline()
                            .xsmall()
                            .label("Browse…")
                            .on_click(
                                cx.listener(move |this, _, window, cx| this.browse(id, window, cx)),
                            ),
                    )
                });
            v_flex()
                .id(("part", id))
                .gap_1()
                .py_1()
                .border_b_1()
                .border_color(border)
                .child(first)
                .child(second)
        });
        let rows: Vec<_> = rows.collect();

        v_flex()
            .id("multipart")
            .gap_0p5()
            .child(header)
            .children(rows)
            .child(
                h_flex()
                    .pt_1()
                    .gap_2()
                    .child(
                        Button::new("add-text")
                            .ghost()
                            .small()
                            .icon(IconName::Plus)
                            .label("Add text")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add(PartValue::Text(String::new()), window, cx)
                            })),
                    )
                    .child(
                        Button::new("add-file")
                            .ghost()
                            .small()
                            .icon(IconName::Plus)
                            .label("Add file")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add(PartValue::Files(Vec::new()), window, cx)
                            })),
                    ),
            )
            .children(
                self.message
                    .clone()
                    .map(|message| div().text_color(muted).child(message)),
            )
    }
}
