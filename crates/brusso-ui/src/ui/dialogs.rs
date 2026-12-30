//! Small modal questions.

use std::rc::Rc;

use gpui::{div, App, AppContext as _, ParentElement as _, SharedString, Window};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    input::{Input, InputEvent, InputState},
    WindowExt as _,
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
        dialog.title(title).child(Input::new(&field)).footer(
            DialogFooter::new()
                .child(
                    Button::new("cancel")
                        .outline()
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
        dialog.title(title).child(div().child(text.clone())).footer(
            DialogFooter::new()
                .child(
                    Button::new("cancel")
                        .outline()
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
