//! The window that writes a collection's HTML documentation.

use crate::ui::bruno::BrunoDialog as _;
use std::path::PathBuf;

use brusso_run::{collection::Collection, docs, docs::DocsOptions};
use gpui::{
    div, px, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    SharedString, Styled as _, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    dialog::DialogFooter,
    h_flex,
    input::{Input, InputState},
    v_flex, ActiveTheme as _, Sizable as _, WindowExt as _,
};

use super::theme;

struct Form {
    root: PathBuf,
    path: Entity<InputState>,
    environments: Vec<(String, bool)>,
    /// What happened, and whether it went wrong.
    note: Option<(String, bool)>,
}

impl Form {
    fn generate(&mut self, cx: &mut Context<Self>) {
        let path = PathBuf::from(self.path.read(cx).value().trim());
        let result = if !path.is_absolute() {
            Err("Give the whole path of the file.".to_string())
        } else {
            Collection::open(&self.root)
                .map_err(|e| e.to_string())
                .and_then(|collection| {
                    let options = DocsOptions {
                        environments: self
                            .environments
                            .iter()
                            .filter(|(_, on)| *on)
                            .map(|(name, _)| name.clone())
                            .collect(),
                        ..DocsOptions::default()
                    };
                    std::fs::write(&path, docs::html(&collection, &options))
                        .map_err(|e| e.to_string())
                })
        };
        self.note = Some(match result {
            Ok(()) => (format!("Written to {}", path.display()), false),
            Err(error) => (format!("Not written: {error}"), true),
        });
        cx.notify();
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let red = theme::status_color(500, cx.theme().is_dark());
        let environments = self
            .environments
            .iter()
            .enumerate()
            .map(|(index, (name, on))| {
                Checkbox::new(("docs-env", index))
                    .label(SharedString::from(name.clone()))
                    .checked(*on)
                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                        this.environments[index].1 = *on;
                        cx.notify();
                    }))
            });
        v_flex()
            .gap_2()
            .child(
                div()
                    .text_color(muted)
                    .child("One HTML page with every request, its docs and examples."),
            )
            .child(div().child("Save to"))
            .child(Input::new(&self.path).small())
            .child(
                h_flex()
                    .gap_3()
                    .flex_wrap()
                    .child(div().text_color(muted).child("Include environments:"))
                    .children(environments.collect::<Vec<_>>()),
            )
            .child(div().text_xs().text_color(muted).child(
                "Secret values are left out. Bodies and examples are included as written: \
                 read the page before sharing it.",
            ))
            .children(self.note.clone().map(|(text, failed)| {
                let line = div().child(SharedString::from(text));
                if failed {
                    line.text_color(red)
                } else {
                    line
                }
            }))
    }
}

pub fn open(root: PathBuf, window: &mut Window, cx: &mut App) {
    let Ok(collection) = Collection::open(&root) else {
        return;
    };
    let folder = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.clone());
    let default = folder.join(docs::file_name(&collection.name));
    let path = cx.new(|cx| {
        let mut state = InputState::new(window, cx);
        state.set_value(default.display().to_string(), window, cx);
        state
    });
    let view = cx.new(|_| Form {
        root,
        path,
        environments: collection
            .environments
            .iter()
            .map(|e| (e.name.clone(), false))
            .collect(),
        note: None,
    });
    window.open_dialog(cx, move |dialog, _, _| {
        let form = view.clone();
        dialog
            .bruno("Generate documentation")
            .w(px(640.))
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
                        Button::new("generate")
                            .primary()
                            .label("Generate")
                            .on_click(move |_, _, cx| {
                                form.update(cx, |form, cx| form.generate(cx));
                            }),
                    ),
            )
    });
}
