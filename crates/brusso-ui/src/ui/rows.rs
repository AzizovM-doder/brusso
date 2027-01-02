//! Bruno's editable name/value table: a blank row always ends it, and the
//! tables of a request have a description column and a bulk editor.

use brusso_bru::KeyValue;
use gpui::{
    div, prelude::FluentBuilder as _, relative, AppContext as _, Context, Entity, EventEmitter,
    InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    menu::DropdownMenu as _,
    v_flex, ActiveTheme as _, Sizable as _,
};

use super::{
    bruno,
    icons::icon,
    theme::{self, r},
};

/// The operators of an assertion, as Bruno writes them before the value.
const OPERATORS: [&str; 28] = [
    "eq",
    "neq",
    "gt",
    "gte",
    "lt",
    "lte",
    "in",
    "notIn",
    "contains",
    "notContains",
    "length",
    "matches",
    "notMatches",
    "startsWith",
    "endsWith",
    "between",
    "isEmpty",
    "isNotEmpty",
    "isNull",
    "isUndefined",
    "isDefined",
    "isTruthy",
    "isFalsy",
    "isJson",
    "isNumber",
    "isString",
    "isBoolean",
    "isArray",
];

/// From `isEmpty` on, an operator takes no value.
fn is_unary(operator: &str) -> bool {
    operator.starts_with("is")
}

/// `eq 200` as its operator and value. Text with no known operator is a value
/// to be equal to.
pub fn split_assertion(text: &str) -> (&'static str, &str) {
    let (first, rest) = text.split_once(' ').unwrap_or((text, ""));
    match OPERATORS.iter().find(|op| **op == first) {
        Some(op) => (op, rest),
        None => ("eq", text),
    }
}

pub fn join_assertion(operator: &str, value: &str) -> String {
    if is_unary(operator) {
        operator.to_string()
    } else {
        format!("{operator} {value}")
    }
}

fn operator_label(operator: &str) -> &str {
    match operator {
        "eq" => "equals",
        "neq" => "notEquals",
        other => other,
    }
}

/// Bruno's bulk editor: one `name:value` per line, `//` before a disabled one.
pub fn to_bulk(rows: &[KeyValue]) -> String {
    rows.iter()
        .map(|row| {
            let off = if row.enabled { "" } else { "//" };
            format!("{off}{}:{}", row.name, row.value)
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The rows of a bulk text. A row keeps the description it had, by name.
pub fn from_bulk(text: &str, before: &[KeyValue]) -> Vec<KeyValue> {
    let mut before: Vec<&KeyValue> = before.iter().collect();
    text.lines()
        .filter_map(|line| {
            let enabled = !line.trim().starts_with("//");
            let line = line.trim().trim_start_matches("//").trim_start();
            let (name, value) = line.split_once(':')?;
            let name = name.trim().to_string();
            let description = match before.iter().position(|b| b.name == name) {
                Some(at) => before.remove(at).description.clone(),
                None => String::new(),
            };
            Some(KeyValue {
                name,
                value: value.trim().to_string(),
                enabled,
                description,
            })
        })
        .collect()
}

/// The user changed the table.
pub struct RowsChanged;

pub struct RowsEditor {
    id: &'static str,
    rows: Vec<Row>,
    /// Names come from elsewhere (path parameters): only values are editable.
    fixed: bool,
    /// A request's table: with descriptions and the bulk editor.
    described: bool,
    /// The heading of the value column.
    value_label: &'static str,
    /// Values are an operator and what it compares with.
    assertion: bool,
    bulk: Option<(Entity<TextareaState>, Subscription)>,
}

struct Row {
    name: Entity<InputState>,
    value: Entity<InputState>,
    description: Entity<InputState>,
    operator: &'static str,
    enabled: bool,
    _subscriptions: [Subscription; 3],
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
            described: false,
            value_label: "Value",
            assertion: false,
            bulk: None,
        };
        this.rows = rows.iter().map(|r| this.row(r, window, cx)).collect();
        this
    }

    /// Adds the description column and the bulk editor.
    pub fn described(mut self) -> Self {
        self.described = true;
        self
    }

    pub fn value_label(mut self, label: &'static str) -> Self {
        self.value_label = label;
        self
    }

    /// Shows the value as an operator and what it compares with.
    pub fn assertion(
        mut self,
        rows: &[KeyValue],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        self.assertion = true;
        self.rows = rows.iter().map(|r| self.row(r, window, cx)).collect();
        self
    }

    fn row(&self, data: &KeyValue, window: &mut Window, cx: &mut Context<Self>) -> Row {
        let blank = data.name.is_empty() && data.value.is_empty() && data.description.is_empty();
        let (operator, value) = if self.assertion {
            split_assertion(&data.value)
        } else {
            ("eq", data.value.as_str())
        };
        // Only the blank row says what goes in its cells.
        let mut input = |placeholder: &'static str, value: &str| {
            let value = value.to_string();
            let state = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(if blank { placeholder } else { "" })
                    .default_value(value)
            });
            let subscription = cx.subscribe(&state, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.emit(RowsChanged);
                    cx.notify();
                }
            });
            (state, subscription)
        };
        let name = if self.assertion { "Expr" } else { "Name" };
        let (name, on_name) = input(name, &data.name);
        let placeholder = if self.assertion { "" } else { self.value_label };
        let (value, on_value) = input(placeholder, value);
        let (description, on_description) = input("Description", &data.description);
        Row {
            name,
            value,
            description,
            operator,
            enabled: data.enabled,
            _subscriptions: [on_name, on_value, on_description],
        }
    }

    fn data(&self, row: &Row, cx: &gpui::App) -> KeyValue {
        let name = row.name.read(cx).value().to_string();
        let mut value = row.value.read(cx).value().to_string();
        if self.assertion && !(name.is_empty() && value.is_empty()) {
            value = join_assertion(row.operator, &value);
        }
        KeyValue {
            name,
            value,
            enabled: row.enabled,
            description: row.description.read(cx).value().to_string(),
        }
    }

    fn is_blank(&self, row: &Row, cx: &gpui::App) -> bool {
        let data = self.data(row, cx);
        data.name.is_empty() && data.value.is_empty() && data.description.is_empty()
    }

    /// The filled-in rows.
    pub fn values(&self, cx: &gpui::App) -> Vec<KeyValue> {
        self.rows
            .iter()
            .filter(|row| !self.is_blank(row, cx))
            .map(|row| self.data(row, cx))
            .collect()
    }

    /// Shows `rows` after they were changed elsewhere. Does not emit.
    pub fn set(&mut self, rows: &[KeyValue], window: &mut Window, cx: &mut Context<Self>) {
        if self.values(cx) == rows {
            return;
        }
        self.rows = rows.iter().map(|r| self.row(r, window, cx)).collect();
        self.bulk = None;
        cx.notify();
    }

    fn open_bulk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.values(cx);
        let text = to_bulk(&before);
        let state = cx.new(|cx| TextareaState::new(window, cx).default_value(text));
        let subscription = cx.subscribe_in(
            &state,
            window,
            move |this, state, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let rows = from_bulk(&state.read(cx).value(), &before);
                    this.rows = rows.iter().map(|r| this.row(r, window, cx)).collect();
                    cx.emit(RowsChanged);
                    cx.notify();
                }
            },
        );
        self.bulk = Some((state, subscription));
        cx.notify();
    }

    /// The button under a request's table that swaps it for the bulk editor.
    fn swap_link(&self, label: &'static str, cx: &mut Context<Self>) -> impl IntoElement {
        let color = theme::hex(theme::colors(cx.theme().is_dark()).link);
        h_flex().mt(r(13.)).h(r(23.5)).justify_end().child(
            div()
                .id("bulk-edit")
                .cursor_pointer()
                .text_size(r(theme::TEXT))
                .text_color(color)
                .child(label)
                .on_click(cx.listener(|this, _, window, cx| {
                    if this.bulk.is_some() {
                        this.bulk = None;
                        cx.notify();
                    } else {
                        this.open_bulk(window, cx);
                    }
                })),
        )
    }

    fn operator_menu(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let chosen = self.rows[index].operator;
        Button::new(("operator", index))
            .ghost()
            .xsmall()
            .w_full()
            .dropdown_caret(true)
            .child(
                div()
                    .flex_1()
                    .text_size(r(theme::TEXT))
                    .child(operator_label(chosen).to_string()),
            )
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.scrollable(true).max_h(gpui::px(320.));
                for operator in OPERATORS {
                    let this = this.clone();
                    menu = menu.item(
                        bruno::choice(operator_label(operator).to_string(), operator == chosen)
                            .on_click(move |_, _, cx| {
                                this.update(cx, |this, cx| {
                                    if let Some(row) = this.rows.get_mut(index) {
                                        row.operator = operator;
                                        cx.emit(RowsChanged);
                                        cx.notify();
                                    }
                                })
                            }),
                    );
                }
                menu
            })
    }
}

impl Render for RowsEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fixed = self.fixed;
        let colors = theme::colors(cx.theme().is_dark());
        let line = theme::hex(colors.table_border);
        let head = theme::hex(colors.sidebar);
        let icon_color = theme::hex(colors.icon);

        if let Some((state, _)) = &self.bulk {
            return v_flex()
                .id(self.id)
                .child(
                    div()
                        .h(r(200.))
                        .border_1()
                        .border_color(line)
                        .rounded(r(6.))
                        .child(
                            Textarea::new(state)
                                .appearance(false)
                                .h_full()
                                .text_size(r(theme::TEXT)),
                        ),
                )
                .child(self.swap_link("Key/Value Edit", cx))
                .into_any_element();
        }

        if !fixed && self.rows.last().is_none_or(|row| !self.is_blank(row, cx)) {
            let blank = KeyValue {
                name: String::new(),
                value: String::new(),
                enabled: true,
                description: String::new(),
            };
            let row = self.row(&blank, window, cx);
            self.rows.push(row);
        }
        let count = self.rows.len();
        let (described, assertion) = (self.described, self.assertion);

        // Bruno's columns: the checkbox, name, value, description, remove.
        let cell = || {
            h_flex()
                .h_full()
                .min_w_0()
                .items_center()
                .border_color(line)
        };
        let check = || cell().w(r(25.)).flex_shrink_0().justify_end();
        let name_cell = || {
            cell().border_r_1().map(|c| {
                if described {
                    c.w(relative(0.2)).flex_shrink_0()
                } else {
                    c.flex_1()
                }
            })
        };
        let operator_cell = || cell().border_r_1().w(r(120.)).flex_shrink_0();
        let value_cell = || {
            cell().border_r_1().map(|c| {
                if assertion {
                    c.w(relative(0.3)).flex_shrink_0()
                } else {
                    c.flex_1()
                }
            })
        };
        let description_cell = || {
            cell().border_r_1().map(|c| {
                if assertion {
                    c.flex_1()
                } else {
                    c.w(relative(0.25)).flex_shrink_0()
                }
            })
        };
        let actions = || {
            cell()
                .w(r(if described { 57. } else { 32. }))
                .flex_shrink_0()
        };

        let title = |text: &'static str| div().px(r(10.)).truncate().child(text);
        let header = h_flex()
            .h(r(30.))
            .bg(head)
            .text_color(theme::hex(colors.heading))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_size(r(theme::TEXT))
            .border_b_1()
            .border_color(line)
            .child(check())
            .child(name_cell().child(title(if assertion { "Expr" } else { "Name" })))
            .when(assertion, |h| {
                h.child(operator_cell().child(title("Operator")))
            })
            .child(value_cell().child(title(self.value_label)))
            .when(described, |h| {
                h.child(description_cell().child(title("Description")))
            })
            .child(actions());

        let mut rows = Vec::new();
        for index in 0..count {
            let blank = !fixed && index + 1 == count;
            let operator = assertion.then(|| self.operator_menu(index, cx));
            let row = &self.rows[index];
            let text = |state: &Entity<InputState>, disabled: bool| {
                Input::new(state)
                    .appearance(false)
                    .text_size(r(theme::TEXT))
                    .disabled(disabled)
            };
            let element = h_flex()
                .id((self.id, index))
                .h(r(if described && !blank { 36. } else { 35. }))
                .when(index + 1 < count, |this| {
                    this.border_b_1().border_color(line)
                })
                .child(check().children((!fixed && !blank).then(|| {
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
                .child(name_cell().child(text(&row.name, fixed)))
                .children(operator.map(|menu| operator_cell().px(r(4.)).child(menu)))
                .child(value_cell().child(text(&row.value, false)))
                .when(described, |this| {
                    this.child(description_cell().child(text(&row.description, false)))
                })
                .child(
                    actions()
                        .justify_center()
                        .children((!fixed && !blank).then(|| {
                            Button::new(("remove", index))
                                .ghost()
                                .xsmall()
                                .child(icon("trash").size(r(18.)).text_color(icon_color))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if index < this.rows.len() {
                                        this.rows.remove(index);
                                        cx.emit(RowsChanged);
                                        cx.notify();
                                    }
                                }))
                        })),
                );
            rows.push(element);
        }

        v_flex()
            .id(self.id)
            .child(
                v_flex()
                    .border_1()
                    .border_color(line)
                    .rounded(r(6.))
                    .overflow_hidden()
                    .child(header)
                    .children(rows),
            )
            .when(described && !fixed && !assertion, |this| {
                this.child(self.swap_link("Bulk Edit", cx))
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{from_bulk, join_assertion, split_assertion, to_bulk};
    use brusso_bru::KeyValue;

    fn pair(name: &str, value: &str, enabled: bool, description: &str) -> KeyValue {
        KeyValue {
            name: name.into(),
            value: value.into(),
            enabled,
            description: description.into(),
        }
    }

    #[test]
    fn bulk_text_keeps_disabled_rows_and_descriptions() {
        let rows = vec![pair("a", "1", true, "first"), pair("b", "x:y", false, "")];
        let text = to_bulk(&rows);
        assert_eq!(text, "a:1\n//b:x:y");
        assert_eq!(from_bulk(&text, &rows), rows);
    }

    #[test]
    fn assertions_split_at_their_operator() {
        assert_eq!(split_assertion("eq 200"), ("eq", "200"));
        assert_eq!(split_assertion("isArray"), ("isArray", ""));
        assert_eq!(split_assertion("200"), ("eq", "200"));
        assert_eq!(join_assertion("isArray", ""), "isArray");
        assert_eq!(join_assertion("gt", "3"), "gt 3");
    }
}
