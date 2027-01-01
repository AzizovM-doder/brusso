//! The schema window of a GraphQL request: pick fields, get the query.

use crate::ui::bruno::BrunoDialog as _;
use std::{collections::BTreeSet, rc::Rc};

use brusso_run::graphql::{build, Operation, Picked, Schema};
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
    input::{Editor, EditorState},
    v_flex, ActiveTheme as _, Selectable as _, Sizable as _, WindowExt as _,
};

/// More rows than this are not drawn; folding some shows the rest.
const MAX_ROWS: usize = 600;

/// Takes the query and its variables.
pub type Use = Rc<dyn Fn(String, String, &mut Window, &mut App)>;

#[derive(Clone)]
struct Row {
    depth: usize,
    path: Vec<String>,
    label: String,
    kind: String,
    foldable: bool,
    /// An argument the query cannot do without.
    fixed: bool,
}

struct Explorer {
    schema: Rc<Schema>,
    operation: Operation,
    open: BTreeSet<Vec<String>>,
    picked: Picked,
    preview: Entity<EditorState>,
    variables: String,
    query: String,
}

impl Explorer {
    fn rows(&self, name: &str, path: &mut Vec<String>, out: &mut Vec<Row>) {
        for field in self.schema.fields(name) {
            if out.len() >= MAX_ROWS {
                return;
            }
            path.push(field.name.clone());
            let foldable = !field.args.is_empty() || self.schema.has_fields(&field.ty.named);
            let mut label = field.name.clone();
            if field.deprecated {
                label.push_str(" (deprecated)");
            }
            out.push(Row {
                depth: path.len() - 1,
                path: path.clone(),
                label,
                kind: field.ty.written.clone(),
                foldable,
                fixed: false,
            });
            if self.open.contains(path) {
                for argument in &field.args {
                    path.push(format!("({})", argument.name));
                    out.push(Row {
                        depth: path.len() - 1,
                        path: path.clone(),
                        label: format!("({})", argument.name),
                        kind: argument.ty.written.clone(),
                        foldable: false,
                        fixed: argument.needed(),
                    });
                    path.pop();
                }
                self.rows(&field.ty.named, path, out);
            }
            path.pop();
        }
        for possible in self.schema.possible(name) {
            path.push(format!("...{possible}"));
            out.push(Row {
                depth: path.len() - 1,
                path: path.clone(),
                label: format!("... on {possible}"),
                kind: String::new(),
                foldable: true,
                fixed: false,
            });
            if self.open.contains(path) {
                self.rows(possible, path, out);
            }
            path.pop();
        }
    }

    fn pick(&mut self, path: &[String], on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if on {
            // What is picked sits inside its parents.
            for end in 1..=path.len() {
                self.picked.insert(path[..end].to_vec());
            }
        } else {
            self.picked.retain(|p| !p.starts_with(path));
        }
        self.write(window, cx);
    }

    fn write(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.query, self.variables) = build(&self.schema, self.operation, &self.picked);
        let mut shown = self.query.clone();
        if !self.variables.is_empty() {
            shown.push_str("\n\n# variables\n");
            shown.push_str(&self.variables);
        }
        self.preview
            .update(cx, |editor, cx| editor.set_value(shown, window, cx));
        cx.notify();
    }
}

impl Render for Explorer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let operations = Operation::ALL
            .into_iter()
            .filter(|op| self.schema.root(*op).is_some())
            .map(|operation| {
                Button::new(operation.word())
                    .ghost()
                    .small()
                    .selected(self.operation == operation)
                    .label(operation.word())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.operation != operation {
                            this.operation = operation;
                            this.picked.clear();
                            this.open.clear();
                            this.write(window, cx);
                        }
                    }))
            });
        let mut rows = Vec::new();
        if let Some(root) = self.schema.root(self.operation) {
            self.rows(root, &mut Vec::new(), &mut rows);
        }
        let tree =
            v_flex()
                .id("schema-tree")
                .w(px(380.))
                .h(px(400.))
                .flex_shrink_0()
                .overflow_y_scroll()
                .children(rows.into_iter().enumerate().map(|(index, row)| {
                    let open = self.open.contains(&row.path);
                    let checked = row.fixed || self.picked.contains(&row.path);
                    let (fold, pick) = (row.path.clone(), row.path.clone());
                    h_flex()
                        .flex_shrink_0()
                        .gap_1()
                        .items_center()
                        .pl(px(14. * row.depth as f32))
                        .child(
                            div()
                                .id(("fold", index))
                                .w(px(14.))
                                .text_color(muted)
                                .when(row.foldable, |d| d.child(if open { "▾" } else { "▸" }))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.open.remove(&fold) {
                                        this.open.insert(fold.clone());
                                    }
                                    cx.notify();
                                })),
                        )
                        .child(Checkbox::new(("pick", index)).checked(checked).on_click(
                            cx.listener(move |this, on: &bool, window, cx| {
                                this.pick(&pick, *on, window, cx)
                            }),
                        ))
                        .child(div().child(SharedString::from(row.label)))
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(SharedString::from(row.kind)),
                        )
                }));
        v_flex()
            .gap_2()
            .child(h_flex().gap_1().children(operations))
            .child(
                h_flex().gap_2().items_start().child(tree).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Editor::new(&self.preview).readonly(true).h(px(400.))),
                ),
            )
    }
}

pub fn open(schema: Rc<Schema>, use_query: Use, window: &mut Window, cx: &mut App) {
    let preview = cx.new(|cx| EditorState::new(window, cx).language("graphql"));
    let view = cx.new(|_| Explorer {
        operation: Operation::Query,
        schema,
        open: BTreeSet::new(),
        picked: Picked::new(),
        preview,
        variables: String::new(),
        query: String::new(),
    });
    window.open_dialog(cx, move |dialog, _, _| {
        let (explorer, use_query) = (view.clone(), use_query.clone());
        dialog
            .bruno("GraphQL schema")
            .w(px(900.))
            .child(view.clone())
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("close")
                            .ghost()
                            .label("Close")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("use-query")
                            .primary()
                            .label("Use this query")
                            .on_click(move |_, window, cx| {
                                let (query, variables) = {
                                    let explorer = explorer.read(cx);
                                    (explorer.query.clone(), explorer.variables.clone())
                                };
                                if !query.is_empty() {
                                    window.close_dialog(cx);
                                    use_query(query, variables, window, cx);
                                }
                            }),
                    ),
            )
    });
}
