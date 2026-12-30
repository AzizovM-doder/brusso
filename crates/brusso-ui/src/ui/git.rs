//! The Git window of a collection: what changed, commit, pull, push and
//! branches.

use std::{collections::BTreeSet, path::PathBuf, rc::Rc};

use brusso_run::git::{Repository, Status};
use gpui::{
    div, prelude::FluentBuilder as _, px, App, AppContext as _, Context, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString,
    StatefulInteractiveElement as _, Styled as _, Task, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    dialog::DialogFooter,
    h_flex,
    input::{Editor, EditorState, Input, InputState},
    v_flex, ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, WindowExt as _,
};

use super::theme;

/// Files may have changed on disk: a pull or a branch switch.
pub type Changed = Rc<dyn Fn(&mut Window, &mut App)>;

/// Everything one look at the repository gives.
struct Seen {
    repository: Repository,
    status: Status,
    branches: Vec<String>,
    log: Vec<String>,
}

fn look(root: &std::path::Path) -> Result<Option<Seen>, String> {
    let Some(repository) = Repository::find(root)? else {
        return Ok(None);
    };
    Ok(Some(Seen {
        status: repository.status()?,
        branches: repository.branches()?,
        log: repository.log(20)?,
        repository,
    }))
}

struct Panel {
    root: PathBuf,
    /// `None` until the first look, and when there is no repository.
    seen: Option<Seen>,
    no_repository: bool,
    /// Paths left out of the next commit.
    excluded: BTreeSet<String>,
    /// Secret-looking paths the user ticked on purpose.
    included: BTreeSet<String>,
    selected: Option<String>,
    diff: Entity<EditorState>,
    message: Entity<InputState>,
    branch: Entity<InputState>,
    /// What the last command said, and whether it failed.
    note: Option<(String, bool)>,
    task: Option<Task<()>>,
    changed: Changed,
}

/// What a button asks Git to do.
enum Action {
    Init,
    Commit(String, Vec<String>),
    Pull,
    Push,
    Switch(String, bool),
}

impl Panel {
    fn picked(&self, path: &str, secret: bool) -> bool {
        if secret {
            self.included.contains(path)
        } else {
            !self.excluded.contains(path)
        }
    }

    /// Runs `action` off the screen's thread, then looks again.
    fn run(&mut self, action: Option<Action>, window: &mut Window, cx: &mut Context<Self>) {
        if self.task.is_some() {
            return;
        }
        let root = self.root.clone();
        let repository = self.seen.as_ref().map(|s| s.repository.clone());
        let touches_files = matches!(action, Some(Action::Pull | Action::Switch(..)));
        let committing = matches!(action, Some(Action::Commit(..)));
        let work = cx.background_executor().spawn(async move {
            let repo = || {
                repository
                    .clone()
                    .ok_or_else(|| "no repository".to_string())
            };
            let said = match action {
                None => Ok(String::new()),
                Some(Action::Init) => Repository::init(&root).map(|()| "Created.".to_string()),
                Some(Action::Commit(message, paths)) => {
                    repo().and_then(|r| r.commit(&message, &paths))
                }
                Some(Action::Pull) => repo().and_then(|r| r.pull()),
                Some(Action::Push) => repo().and_then(|r| r.push()).map(|_| "Pushed.".to_string()),
                Some(Action::Switch(name, create)) => repo()
                    .and_then(|r| r.switch(&name, create))
                    .map(|()| format!("Now on {name}.")),
            };
            (said, look(&root))
        });
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let (said, seen) = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.task = None;
                let succeeded = said.is_ok();
                this.note = match said {
                    Ok(text) if text.trim().is_empty() => None,
                    Ok(text) => Some((text.trim().to_string(), false)),
                    Err(error) => Some((error, true)),
                };
                match seen {
                    Ok(seen) => {
                        this.no_repository = seen.is_none();
                        this.seen = seen;
                    }
                    Err(error) => this.note = Some((error, true)),
                }
                if succeeded && committing {
                    this.message
                        .update(cx, |input, cx| input.set_value("", window, cx));
                }
                if touches_files && succeeded {
                    (this.changed)(window, cx);
                }
                let still = this.selected.clone();
                this.select(still, window, cx);
            });
        }));
        cx.notify();
    }

    fn select(&mut self, path: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let change = self.seen.as_ref().and_then(|seen| {
            let changes = &seen.status.changes;
            changes
                .iter()
                .find(|c| Some(&c.path) == path.as_ref())
                .or_else(|| changes.first())
                .cloned()
        });
        let text = match (&change, &self.seen) {
            (Some(change), Some(seen)) => {
                seen.repository.diff(change).unwrap_or_else(|error| error)
            }
            _ => String::new(),
        };
        self.selected = change.map(|c| c.path);
        self.diff
            .update(cx, |editor, cx| editor.set_value(text, window, cx));
        cx.notify();
    }

    fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let message = self.message.read(cx).value().to_string();
        let paths = self
            .seen
            .iter()
            .flat_map(|s| &s.status.changes)
            .filter(|c| self.picked(&c.path, c.is_secret()))
            .map(|c| c.path.clone())
            .collect();
        self.run(Some(Action::Commit(message, paths)), window, cx);
    }
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let dark = cx.theme().is_dark();
        let hover = cx.theme().accent;
        let border = cx.theme().border;
        let red = theme::status_color(500, dark);
        let busy = self.task.is_some();
        let note = self.note.clone().map(|(text, failed)| {
            let line = div()
                .id("git-note")
                .max_h(px(90.))
                .overflow_y_scroll()
                .child(SharedString::from(text));
            if failed {
                line.text_color(red)
            } else {
                line.text_color(muted)
            }
        });
        let Some(seen) = &self.seen else {
            return v_flex()
                .gap_2()
                .text_sm()
                .when(busy, |this| this.child("Reading…"))
                .when(self.no_repository, |this| {
                    this.child("This collection is not in a Git repository.")
                        .child(
                            h_flex().child(
                                Button::new("git-init")
                                    .primary()
                                    .small()
                                    .label("Create a repository here")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.run(Some(Action::Init), window, cx)
                                    })),
                            ),
                        )
                })
                .children(note);
        };
        let status = &seen.status;
        let sync = match &status.upstream {
            Some(upstream) => format!(
                "{upstream}: {} to push, {} to pull",
                status.ahead, status.behind
            ),
            None => "no upstream".to_string(),
        };
        let header = h_flex()
            .gap_2()
            .items_center()
            .child(div().child(SharedString::from(status.branch.clone())))
            .child(div().text_color(muted).child(SharedString::from(sync)))
            .child(div().flex_1())
            .child(
                Button::new("git-pull")
                    .outline()
                    .small()
                    .label("Pull")
                    .disabled(busy)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.run(Some(Action::Pull), window, cx)),
                    ),
            )
            .child(
                Button::new("git-push")
                    .outline()
                    .small()
                    .label("Push")
                    .disabled(busy)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.run(Some(Action::Push), window, cx)),
                    ),
            )
            .child(
                Button::new("git-refresh")
                    .ghost()
                    .small()
                    .label("Refresh")
                    .loading(busy)
                    .on_click(cx.listener(|this, _, window, cx| this.run(None, window, cx))),
            );
        let branches = seen.branches.iter().enumerate().map(|(index, name)| {
            let target = name.clone();
            Button::new(("git-branch", index))
                .ghost()
                .xsmall()
                .selected(*name == status.branch)
                .label(SharedString::from(name.clone()))
                .disabled(busy)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.run(Some(Action::Switch(target.clone(), false)), window, cx)
                }))
        });
        let branch_row = h_flex()
            .gap_1()
            .items_center()
            .flex_wrap()
            .child(div().text_color(muted).child("Branches:"))
            .children(branches.collect::<Vec<_>>())
            .child(div().w(px(180.)).child(Input::new(&self.branch).small()))
            .child(
                Button::new("git-new-branch")
                    .outline()
                    .xsmall()
                    .label("New branch")
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, window, cx| {
                        let name = this.branch.read(cx).value().to_string();
                        this.run(Some(Action::Switch(name, true)), window, cx)
                    })),
            );
        let changes =
            status.changes.iter().enumerate().map(|(index, change)| {
                let secret = change.is_secret();
                let picked = self.picked(&change.path, secret);
                let selected = self.selected.as_ref() == Some(&change.path);
                let (tick, show) = (change.path.clone(), change.path.clone());
                h_flex()
                    .flex_shrink_0()
                    .gap_1()
                    .items_center()
                    .when(selected, |this| this.bg(hover))
                    .child(Checkbox::new(("git-file", index)).checked(picked).on_click(
                        cx.listener(move |this, on: &bool, _, cx| {
                            let list = if secret {
                                &mut this.included
                            } else {
                                &mut this.excluded
                            };
                            // Secret files are listed when in, others when out.
                            if *on == secret {
                                list.insert(tick.clone());
                            } else {
                                list.remove(&tick);
                            }
                            cx.notify();
                        }),
                    ))
                    .child(
                        div()
                            .w(px(14.))
                            .text_color(muted)
                            .child(change.code.to_string()),
                    )
                    .child(
                        div()
                            .id(("git-path", index))
                            .flex_1()
                            .cursor_pointer()
                            .when(secret, |d| d.text_color(red))
                            .child(SharedString::from(change.path.clone()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.select(Some(show.clone()), window, cx)
                            })),
                    )
            });
        let secrets = status.changes.iter().any(|c| c.is_secret());
        let files = v_flex()
            .w(px(330.))
            .flex_shrink_0()
            .gap_1()
            .child(
                v_flex()
                    .id("git-changes")
                    .h(px(250.))
                    .overflow_y_scroll()
                    .when(status.changes.is_empty(), |this| {
                        this.child(div().text_color(muted).child("Nothing to commit."))
                    })
                    .children(changes.collect::<Vec<_>>()),
            )
            .when(secrets, |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(red)
                        .child("Red files may hold secrets; they are not ticked."),
                )
            })
            .child(Input::new(&self.message).small())
            .child(
                h_flex().child(
                    Button::new("git-commit")
                        .primary()
                        .small()
                        .label("Commit ticked files")
                        .disabled(busy || status.changes.is_empty())
                        .on_click(cx.listener(|this, _, window, cx| this.commit(window, cx))),
                ),
            );
        let log = v_flex()
            .id("git-log")
            .max_h(px(90.))
            .overflow_y_scroll()
            .border_t_1()
            .border_color(border)
            .pt_1()
            .text_xs()
            .text_color(muted)
            .children(seen.log.iter().map(|line| {
                div()
                    .flex_shrink_0()
                    .child(SharedString::from(line.clone()))
            }));
        v_flex()
            .gap_2()
            .text_sm()
            .child(header)
            .child(branch_row)
            .child(
                h_flex().gap_2().items_start().child(files).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Editor::new(&self.diff).readonly(true).h(px(320.))),
                ),
            )
            .children(note)
            .child(log)
    }
}

pub fn open(root: PathBuf, changed: Changed, window: &mut Window, cx: &mut App) {
    let diff = cx.new(|cx| EditorState::new(window, cx).language("diff"));
    let message = cx.new(|cx| InputState::new(window, cx).placeholder("Commit message"));
    let branch = cx.new(|cx| InputState::new(window, cx).placeholder("new-branch-name"));
    let view = cx.new(|_| Panel {
        root,
        seen: None,
        no_repository: false,
        excluded: BTreeSet::new(),
        included: BTreeSet::new(),
        selected: None,
        diff,
        message,
        branch,
        note: None,
        task: None,
        changed,
    });
    view.update(cx, |panel, cx| panel.run(None, window, cx));
    window.open_dialog(cx, move |dialog, _, _| {
        dialog.title("Git").w(px(940.)).child(view.clone()).footer(
            DialogFooter::new().child(
                Button::new("close")
                    .outline()
                    .label("Close")
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            ),
        )
    });
}
