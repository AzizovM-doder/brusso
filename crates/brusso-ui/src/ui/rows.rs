//! Bruno's editable name/value table.

use brusso_bru::KeyValue;
use gpui::{
    div, px, AppContext as _, Context, Entity, EventEmitter, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Subscription, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex, ActiveTheme as _, IconName, Sizable as _,
};

/// The user changed the table.
pub struct RowsChanged;

pub struct RowsEditor {
    id: &'static str,
    rows: Vec<Row>,
    /// Names come from elsewhere (path parameters): only values are editable.
    fixed: bool,
}

struct Row {
    name: Entity<InputState>,
    value: Entity<InputState>,
    enabled: bool,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<RowsChanged> for RowsEditor {}

impl RowsEditor {
    pub fn new(
        id: &'static str,
        fixed: bool,
        rows: &[KeyValue],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = RowsEditor {
            id,
            rows: Vec::new(),
            fixed,
        };
        this.rows = rows.iter().map(|r| this.row(r, window, cx)).collect();
        this
    }

    fn row(&self, data: &KeyValue, window: &mut Window, cx: &mut Context<Self>) -> Row {
        let mut input = |placeholder: &'static str, value: &str| {
            let value = value.to_string();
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
        let (name, on_name) = input("Name", &data.name);
        let (value, on_value) = input("Value", &data.value);
        Row {
            name,
            value,
            enabled: data.enabled,
            _subscriptions: [on_name, on_value],
        }
    }

    /// The filled-in rows.
    pub fn values(&self, cx: &gpui::App) -> Vec<KeyValue> {
        self.rows
            .iter()
            .map(|row| KeyValue {
                name: row.name.read(cx).value().to_string(),
                value: row.value.read(cx).value().to_string(),
                enabled: row.enabled,
            })
            .filter(|r| !(r.name.is_empty() && r.value.is_empty()))
            .collect()
    }

    /// Shows `rows` after they were changed elsewhere. Does not emit.
    pub fn set(&mut self, rows: &[KeyValue], window: &mut Window, cx: &mut Context<Self>) {
        if self.values(cx) == rows {
            return;
        }
        self.rows = rows.iter().map(|r| self.row(r, window, cx)).collect();
        cx.notify();
    }
}

impl Render for RowsEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fixed = self.fixed;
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
            .child(div().flex_1().child("Value"))
            .child(div().w(px(24.)));

        let rows = self.rows.iter().enumerate().map(|(index, row)| {
            h_flex()
                .id((self.id, index))
                .gap_2()
                .py_0p5()
                .items_center()
                .child(div().w(px(20.)).children((!fixed).then(|| {
                    Checkbox::new(("enabled", index))
                        .checked(row.enabled)
                        .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                            if let Some(row) = this.rows.get_mut(index) {
                                row.enabled = *checked;
                                cx.emit(RowsChanged);
                                cx.notify();
                            }
                        }))
                })))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&row.name).small().disabled(fixed)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&row.value).small()),
                )
                .child(div().w(px(24.)).children((!fixed).then(|| {
                    Button::new(("remove", index))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if index < this.rows.len() {
                                this.rows.remove(index);
                                cx.emit(RowsChanged);
                                cx.notify();
                            }
                        }))
                })))
        });

        v_flex()
            .id(self.id)
            .gap_0p5()
            .child(header)
            .children(rows.collect::<Vec<_>>())
            .children((!fixed).then(|| {
                h_flex().pt_1().child(
                    Button::new("add-row")
                        .ghost()
                        .small()
                        .icon(IconName::Plus)
                        .label("Add")
                        .on_click(cx.listener(|this, _, window, cx| {
                            let blank = KeyValue {
                                name: String::new(),
                                value: String::new(),
                                enabled: true,
                            };
                            let row = this.row(&blank, window, cx);
                            this.rows.push(row);
                            cx.notify();
                        })),
                )
            }))
    }
}
