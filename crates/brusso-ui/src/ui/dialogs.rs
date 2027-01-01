//! Small modal questions.

use crate::ui::bruno::BrunoDialog as _;
use crate::ui::theme::{self, r};
use std::rc::Rc;

use gpui::{div, App, AppContext as _, ParentElement as _, SharedString, Styled as _, Window};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    input::{Input, InputEvent, InputState},
    v_flex, WindowExt as _,
};

type Named = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// Asks for a name.
pub fn prompt(
    title: &'static str,
    initial: String,
    ok: &'static str,
    window: &mut Window,
    cx: &mut App,
    on_ok: impl Fn(String, &mut Window, &mut App) + 'static,
) {
    let input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder("Name")
            .default_value(initial)
    });
    let on_ok: Named = Rc::new(on_ok);
    let finish = {
        let input = input.clone();
        Rc::new(move |window: &mut Window, cx: &mut App| {
            let name = input.read(cx).value().trim().to_string();
            if !name.is_empty() {
                window.close_dialog(cx);
                on_ok(name, window, cx);
            }
        })
    };
    // Enter in the field is the same as the button.
    let enter = finish.clone();
    window
        .subscribe(&input, cx, move |_, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) && window.has_active_dialog(cx) {
                enter(window, cx);
            }
        })
        .detach();
    let field = input.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let finish = finish.clone();
        // Bruno names the line it asks for.
        let label = match title {
            "New folder" => "Folder Name",
            "Clone repository (URL)" => "Repository URL",
            _ => "Name",
        };
        let line = v_flex()
            .gap(r(4.))
            .child(div().text_size(r(theme::TEXT)).child(label))
            .child(Input::new(&field));
        dialog.bruno(title).child(line).footer(
            DialogFooter::new()
                .child(
                    Button::new("cancel")
                        .ghost()
                        .label("Cancel")
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .child(
                    Button::new("ok")
                        .primary()
                        .label(ok)
                        .on_click(move |_, window, cx| finish(window, cx)),
                ),
        )
    });
    input.update(cx, |input, cx| input.focus(window, cx));
}

/// Asks before something that cannot be undone.
pub fn confirm(
    title: &'static str,
    text: impl Into<SharedString>,
    ok: &'static str,
    window: &mut Window,
    cx: &mut App,
    on_ok: impl Fn(&mut Window, &mut App) + 'static,
) {
    let text: SharedString = text.into();
    let on_ok = Rc::new(on_ok);
    window.open_dialog(cx, move |dialog, _, _| {
        let on_ok = on_ok.clone();
        dialog.bruno(title).child(div().child(text.clone())).footer(
            DialogFooter::new()
                .child(
                    Button::new("cancel")
                        .ghost()
                        .label("Cancel")
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                )
                .child(
                    Button::new("ok")
                        .primary()
                        .label(ok)
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            on_ok(window, cx);
                        }),
                ),
        )
    });
}

type Answered = Rc<dyn Fn(Vec<(String, String)>, &mut Window, &mut App)>;

/// Asks for a value for each of `names`.
pub fn questions(
    title: &'static str,
    names: Vec<String>,
    ok: &'static str,
    window: &mut Window,
    cx: &mut App,
    on_ok: impl Fn(Vec<(String, String)>, &mut Window, &mut App) + 'static,
) {
    let inputs: Vec<_> = names
        .iter()
        .map(|_| cx.new(|cx| InputState::new(window, cx).placeholder("Value")))
        .collect();
    let on_ok: Answered = Rc::new(on_ok);
    let finish = {
        let (names, inputs) = (names.clone(), inputs.clone());
        Rc::new(move |window: &mut Window, cx: &mut App| {
            let answers = names
                .iter()
                .zip(&inputs)
                .map(|(name, input)| (name.clone(), input.read(cx).value().to_string()))
                .collect();
            window.close_dialog(cx);
            on_ok(answers, window, cx);
        })
    };
    for input in &inputs {
        let enter = finish.clone();
        window
            .subscribe(input, cx, move |_, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) && window.has_active_dialog(cx) {
                    enter(window, cx);
                }
            })
            .detach();
    }
    let fields = inputs.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let finish = finish.clone();
        dialog
            .bruno(title)
            .child(
                v_flex()
                    .gap_2()
                    .children(names.iter().zip(&fields).map(|(name, input)| {
                        v_flex()
                            .child(div().pb_1().child(SharedString::from(name.clone())))
                            .child(Input::new(input))
                    })),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("cancel")
                            .ghost()
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("ok")
                            .primary()
                            .label(ok)
                            .on_click(move |_, window, cx| finish(window, cx)),
                    ),
            )
    });
    if let Some(first) = inputs.first() {
        first.update(cx, |input, cx| input.focus(window, cx));
    }
}
