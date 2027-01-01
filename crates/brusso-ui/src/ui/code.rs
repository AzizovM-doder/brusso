//! The "Generate code" window.

use crate::ui::bruno::BrunoDialog as _;
use std::path::PathBuf;

use brusso_bru::Document;
use brusso_run::{codegen::Language, Context as RunContext};
use gpui::{
    px, App, AppContext as _, ClipboardItem, Context, Entity, IntoElement, ParentElement as _,
    Render, Styled as _, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    h_flex,
    input::{Editor, EditorState},
    v_flex, Selectable as _, Sizable as _, WindowExt as _,
};

struct Code {
    context: RunContext,
    path: PathBuf,
    doc: Document,
    language: Language,
    editor: Entity<EditorState>,
}

impl Code {
    fn text(&self) -> String {
        self.context
            .snippet(&self.path, &self.doc, self.language)
            .unwrap_or_else(|error| format!("Cannot write this request as code: {error}"))
    }

    fn choose(&mut self, language: Language, window: &mut Window, cx: &mut Context<Self>) {
        self.language = language;
        let text = self.text();
        self.editor.update(cx, |editor, cx| {
            editor.set_highlighter(language.syntax(), cx);
            editor.set_value(text, window, cx);
        });
        cx.notify();
    }
}

impl Render for Code {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .children(Language::ALL.map(|language| {
                        Button::new(language.label())
                            .ghost()
                            .small()
                            .selected(self.language == language)
                            .label(language.label())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.choose(language, window, cx)
                            }))
                    })),
            )
            .child(Editor::new(&self.editor).readonly(true).h(px(360.)))
    }
}

/// Opens the window for the request in `doc`.
pub fn open(context: RunContext, path: PathBuf, doc: Document, window: &mut Window, cx: &mut App) {
    let editor = cx.new(|cx| EditorState::new(window, cx).language("bash"));
    let form = cx.new(|_| Code {
        context,
        path,
        doc,
        language: Language::Curl,
        editor: editor.clone(),
    });
    form.update(cx, |form, cx| form.choose(Language::Curl, window, cx));
    let body = form.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let editor = editor.clone();
        dialog
            .bruno("Generate code")
            .w(px(760.))
            .child(body.clone())
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("close")
                            .ghost()
                            .label("Close")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(Button::new("copy").primary().label("Copy").on_click(
                        move |_, _, cx| {
                            let text = editor.read(cx).value().to_string();
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                        },
                    )),
            )
    });
}
