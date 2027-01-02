//! Bruno's Git UI tab of a collection: the changes and their diff, commits,
//! stashes, the remote and the branches.

use std::{path::PathBuf, rc::Rc};

use brusso_run::git::{Change, Repository, Status};
use gpui::{
    div, prelude::FluentBuilder as _, AnyElement, App, AppContext as _, ClipboardItem, Context,
    Entity, EventEmitter, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, SharedString, StatefulInteractiveElement as _, Styled as _, Task, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Editor, EditorState, Input, InputState},
    menu::DropdownMenu as _,
    v_flex, ActiveTheme as _, Disableable as _, Sizable as _,
};

use super::{
    bruno, dialogs,
    icons::icon,
    theme::{self, r},
};

/// Files may have changed on disk: a pull or a branch switch.
pub type Changed = Rc<dyn Fn(&mut Window, &mut App)>;

/// The user asks for a shell in the collection's folder.
pub struct OpenTerminal;

/// Everything one look at the repository gives.
struct Seen {
    repository: Repository,
    status: Status,
    branches: Vec<String>,
    log: Vec<String>,
    merging: bool,
    remote: Option<String>,
    stashes: Vec<String>,
}

fn look(root: &std::path::Path) -> Result<Option<Seen>, String> {
    let Some(repository) = Repository::find(root)? else {
        return Ok(None);
    };
    Ok(Some(Seen {
        status: repository.status()?,
        branches: repository.branches()?,
        log: repository.log(50)?,
        merging: repository.merging()?,
        remote: repository.remote()?,
        stashes: repository.stashes()?,
        repository,
    }))
}

/// What the right side shows.
#[derive(Clone, PartialEq, Eq)]
enum Shown {
    /// The remote and what can be done with it.
    Remote,
    /// The diff of one file, as staged or as on disk.
    File(String, bool),
    Commits,
    Stashes,
}

/// What a button asks Git to do.
enum Action {
    Init,
    Commit(String),
    Stage(Vec<String>),
    Unstage(Vec<String>),
    Discard(Vec<Change>),
    Pull,
    Push,
    Switch(String, bool),
    Merge(String),
    AbortMerge,
    /// Keeps this branch's version of a conflicted file, or the other one.
    Resolve(String, bool),
    SetRemote(String),
    Identity(String, String),
    Stash,
    StashPop,
}

impl Action {
    /// Whether the collection's files may differ afterwards.
    fn touches_files(&self) -> bool {
        matches!(
            self,
            Action::Discard(_)
                | Action::Pull
                | Action::Switch(..)
                | Action::Merge(_)
                | Action::AbortMerge
                | Action::Resolve(..)
                | Action::Stash
                | Action::StashPop
        )
    }

    fn perform(
        self,
        root: &std::path::Path,
        repository: Option<&Repository>,
    ) -> Result<String, String> {
        if let Action::Init = self {
            return Repository::init(root).map(|()| "Created.".to_string());
        }
        let repo = repository.ok_or("no repository")?;
        let done = |said: &str| said.to_string();
        match self {
            Action::Init => Ok(String::new()),
            Action::Commit(message) => repo.commit_staged(&message),
            Action::Stage(paths) => repo.stage(&paths).map(|()| String::new()),
            Action::Unstage(paths) => repo.unstage(&paths).map(|()| String::new()),
            Action::Discard(changes) => changes
                .iter()
                .try_for_each(|change| repo.discard_unstaged(change))
                .map(|()| String::new()),
            Action::Pull => repo.pull(),
            Action::Push => repo.push().map(|_| done("Pushed.")),
            Action::Switch(name, create) => repo
                .switch(&name, create)
                .map(|()| format!("Now on {name}.")),
            Action::Merge(name) => repo.merge(&name),
            Action::AbortMerge => repo.abort_merge().map(|()| done("Merge given up.")),
            Action::Resolve(path, ours) => repo
                .resolve(&path, ours)
                .map(|()| format!("Resolved {path}.")),
            Action::SetRemote(address) => repo.set_remote(&address).map(|()| String::new()),
            Action::Identity(name, email) => repo
                .set_identity(&name, &email)
                .map(|()| done("Saved. Commit again.")),
            Action::Stash => repo.stash(),
            Action::StashPop => repo.stash_pop(),
        }
    }
}

/// Git stopped because it would have had to ask for a password.
fn wants_sign_in(error: &str) -> bool {
    [
        "could not read Username",
        "could not read Password",
        "terminal prompts disabled",
        "Permission denied (publickey",
        "Authentication failed",
    ]
    .iter()
    .any(|words| error.contains(words))
}

/// Git does not know whom to name as the author.
fn wants_identity(error: &str) -> bool {
    error.contains("Please tell me who you are") || error.contains("unable to auto-detect email")
}

pub struct GitView {
    root: PathBuf,
    name: String,
    /// `None` until the first look, and when there is no repository.
    seen: Option<Seen>,
    no_repository: bool,
    shown: Shown,
    diff: Entity<EditorState>,
    message: Entity<InputState>,
    address: Entity<InputState>,
    author: Entity<InputState>,
    email: Entity<InputState>,
    need_identity: bool,
    changes_open: bool,
    links_open: bool,
    /// What the last command said, and whether it failed.
    note: Option<(String, bool)>,
    task: Option<Task<()>>,
    changed: Changed,
}

impl EventEmitter<OpenTerminal> for GitView {}

impl GitView {
    pub fn new(
        root: PathBuf,
        name: String,
        changed: Changed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut input = |hint: &'static str, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).placeholder(hint))
        };
        let message = input("Enter commit message...", cx);
        let address = input("https://github.com/you/collection.git", cx);
        let author = input("Your name", cx);
        let email = input("you@example.com", cx);
        let diff = cx.new(|cx| EditorState::new(window, cx).language("diff"));
        GitView {
            root,
            name,
            seen: None,
            no_repository: false,
            shown: Shown::Remote,
            diff,
            message,
            address,
            author,
            email,
            need_identity: false,
            changes_open: true,
            links_open: true,
            note: None,
            task: None,
            changed,
        }
    }

    /// Reads the repository again.
    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run(None, window, cx);
    }

    /// Runs `action` off the screen's thread, then looks again.
    fn run(&mut self, action: Option<Action>, window: &mut Window, cx: &mut Context<Self>) {
        if self.task.is_some() {
            return;
        }
        let root = self.root.clone();
        let repository = self.seen.as_ref().map(|s| s.repository.clone());
        let touches_files = action.as_ref().is_some_and(Action::touches_files);
        // A merge with conflicts fails, and has still rewritten files.
        let merge = matches!(action, Some(Action::Merge(_) | Action::Pull));
        let committing = matches!(action, Some(Action::Commit(_)));
        let work = cx.background_executor().spawn(async move {
            let said = match action {
                Some(action) => action.perform(&root, repository.as_ref()),
                None => Ok(String::new()),
            };
            (said, look(&root))
        });
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let (said, seen) = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.task = None;
                let succeeded = said.is_ok();
                this.need_identity = said.as_ref().is_err_and(|e| wants_identity(e));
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
                if touches_files && (succeeded || merge) {
                    (this.changed)(window, cx);
                }
                this.show(this.shown.clone(), window, cx);
            });
        }));
        cx.notify();
    }

    fn show(&mut self, shown: Shown, window: &mut Window, cx: &mut Context<Self>) {
        let mut shown = shown;
        let mut text = String::new();
        if let (Shown::File(path, staged), Some(seen)) = (&shown, &self.seen) {
            // After staging, the same file is shown on the other side.
            let change = seen.status.changes.iter().find(|c| c.path == *path);
            match change {
                Some(change) => {
                    let staged = if *staged {
                        change.staged
                    } else {
                        !change.unstaged
                    };
                    text = seen
                        .repository
                        .diff_of(change, staged)
                        .unwrap_or_else(|error| error);
                    shown = Shown::File(path.clone(), staged);
                }
                None => shown = Shown::Remote,
            }
        }
        self.shown = shown;
        self.diff
            .update(cx, |editor, cx| editor.set_value(text, window, cx));
        cx.notify();
    }

    fn act(&self, id: &'static str, name: &'static str, cx: &App) -> Button {
        let colors = theme::colors(cx.theme().is_dark());
        Button::new(id)
            .ghost()
            .xsmall()
            .child(icon(name).size(r(14.)).text_color(theme::hex(colors.icon)))
            .disabled(self.task.is_some())
    }

    /// A button that runs `action`.
    fn runs(
        button: Button,
        action: impl Fn() -> Action + 'static,
        cx: &mut Context<Self>,
    ) -> Button {
        button.on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            this.run(Some(action()), window, cx)
        }))
    }

    fn heading(
        &self,
        id: &'static str,
        title: &'static str,
        open: bool,
        cx: &mut Context<Self>,
        toggle: impl Fn(&mut Self) + 'static,
    ) -> impl IntoElement {
        let colors = theme::colors(cx.theme().is_dark());
        h_flex()
            .id(id)
            .h(r(30.))
            .flex_shrink_0()
            .px(r(10.))
            .gap(r(8.))
            .items_center()
            .cursor_pointer()
            .text_color(theme::hex(colors.accent_text))
            .font_weight(FontWeight::SEMIBOLD)
            .child(icon(if open { "chevron-up" } else { "chevron-down" }).size(r(14.)))
            .child(title)
            .on_click(cx.listener(move |this, _, _, cx| {
                toggle(this);
                cx.notify();
            }))
    }

    /// One changed file of the staged or the unstaged list.
    fn file(
        &self,
        index: usize,
        change: &Change,
        staged: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dark = cx.theme().is_dark();
        let colors = theme::colors(dark);
        let hover = theme::hex(colors.row_hover);
        let chosen = theme::hex(colors.row_selected);
        let (letter, color) = match change.code {
            '?' => ("U", theme::method_color("GET", dark)),
            'A' => ("A", theme::method_color("GET", dark)),
            'D' => ("D", theme::method_color("DELETE", dark)),
            'U' => ("!", theme::method_color("DELETE", dark)),
            'R' => ("R", theme::hex(colors.link)),
            _ => ("M", theme::hex(colors.accent_text)),
        };
        let side = if staged { "staged" } else { "unstaged" };
        let selected = self.shown == Shown::File(change.path.clone(), staged);
        let group = SharedString::from(format!("git-{side}-{index}"));
        let path = change.path.clone();
        let mut tools = h_flex()
            .flex_shrink_0()
            .invisible()
            .group_hover(group.clone(), |s| s.visible());
        if change.code == 'U' {
            for (ours, label) in [(true, "Mine"), (false, "Theirs")] {
                let path = path.clone();
                tools = tools.child(Self::runs(
                    Button::new((label, index)).ghost().xsmall().label(label),
                    move || Action::Resolve(path.clone(), ours),
                    cx,
                ));
            }
        } else if staged {
            let path = path.clone();
            tools = tools.child(Self::runs(
                self.act("git-unstage", "minus", cx).tooltip("Unstage"),
                move || Action::Unstage(vec![path.clone()]),
                cx,
            ));
        } else {
            let discard = change.clone();
            let lost = if change.code == '?' {
                "This new file will be deleted."
            } else {
                "What is not staged will be lost."
            };
            tools = tools.child(
                self.act("git-discard", "undo-2", cx)
                    .tooltip("Discard")
                    .on_click(cx.listener(move |_, _, window, cx| {
                        cx.stop_propagation();
                        let (this, change) = (cx.entity(), discard.clone());
                        dialogs::confirm(
                            "Discard changes",
                            format!("{}: {lost}", change.path),
                            "Discard",
                            window,
                            cx,
                            move |window, cx| {
                                let action = Action::Discard(vec![change.clone()]);
                                this.update(cx, |this, cx| this.run(Some(action), window, cx))
                            },
                        );
                    })),
            );
            let path = path.clone();
            tools = tools.child(Self::runs(
                self.act("git-stage", "plus", cx).tooltip("Stage"),
                move || Action::Stage(vec![path.clone()]),
                cx,
            ));
        }
        h_flex()
            .id((side, index))
            .group(group)
            .h(r(27.5))
            .flex_shrink_0()
            .px(r(8.))
            .gap(r(4.))
            .items_center()
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .when(selected, |s| s.bg(chosen))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .when(change.is_secret(), |d| {
                        d.text_color(theme::method_color("DELETE", dark))
                    })
                    .child(SharedString::from(change.path.clone())),
            )
            .child(tools)
            .child(
                div()
                    .w(r(12.))
                    .flex_shrink_0()
                    .text_size(r(theme::TINY))
                    .text_color(color)
                    .child(letter),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.show(Shown::File(path.clone(), staged), window, cx)
            }))
            .into_any_element()
    }

    /// The staged or the unstaged files under their heading.
    fn list(&self, staged: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let colors = theme::colors(cx.theme().is_dark());
        let line = theme::hex(colors.border);
        let seen = self.seen.as_ref()?;
        let changes: Vec<Change> = seen
            .status
            .changes
            .iter()
            .filter(|c| if staged { c.staged } else { c.unstaged })
            .cloned()
            .collect();
        if staged && changes.is_empty() {
            return None;
        }
        // Files that may hold secrets are staged one by one, on purpose.
        let paths: Vec<String> = changes
            .iter()
            .filter(|c| staged || (!c.is_secret() && c.code != 'U'))
            .map(|c| c.path.clone())
            .collect();
        let tracked: Vec<Change> = changes.iter().filter(|c| c.code != 'U').cloned().collect();
        let mut head = h_flex()
            .h(r(28.))
            .gap(r(2.))
            .items_center()
            .child(div().flex_1().child(if staged {
                "Staged Changes"
            } else {
                "Unstaged Changes"
            }));
        if staged {
            head = head.child(Self::runs(
                self.act("git-unstage-all", "minus", cx)
                    .tooltip("Unstage all"),
                move || Action::Unstage(paths.clone()),
                cx,
            ));
        } else {
            head = head
                .child(
                    self.act("git-discard-all", "undo-2", cx)
                        .tooltip("Discard all")
                        .disabled(tracked.is_empty() || self.task.is_some())
                        .on_click(cx.listener(move |_, _, window, cx| {
                            let (this, changes) = (cx.entity(), tracked.clone());
                            dialogs::confirm(
                                "Discard changes",
                                format!(
                                    "{} files: what is not staged will be lost and new files \
                                     deleted.",
                                    changes.len()
                                ),
                                "Discard",
                                window,
                                cx,
                                move |window, cx| {
                                    let action = Action::Discard(changes.clone());
                                    this.update(cx, |this, cx| this.run(Some(action), window, cx))
                                },
                            );
                        })),
                )
                .child(Self::runs(
                    self.act("git-stage-all", "plus", cx).tooltip("Stage all"),
                    move || Action::Stage(paths.clone()),
                    cx,
                ));
        }
        head = head.child(
            div()
                .ml(r(4.))
                .px(r(6.))
                .rounded(r(6.))
                .bg(theme::hex(colors.row_selected))
                .text_size(r(theme::TINY))
                .child(changes.len().to_string()),
        );
        let rows: Vec<AnyElement> = changes
            .iter()
            .enumerate()
            .map(|(index, change)| self.file(index, change, staged, cx))
            .collect();
        Some(
            v_flex()
                .flex_shrink_0()
                .px(r(10.))
                .child(head)
                .when(!rows.is_empty(), |this| {
                    this.child(
                        v_flex()
                            .border_1()
                            .border_color(line)
                            .rounded(r(6.))
                            .overflow_hidden()
                            .children(rows),
                    )
                })
                .into_any_element(),
        )
    }

    fn link(
        &self,
        id: &'static str,
        name: &'static str,
        label: &'static str,
        shown: Shown,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = theme::colors(cx.theme().is_dark());
        let hover = theme::hex(colors.row_hover);
        let chosen = theme::hex(colors.row_selected);
        h_flex()
            .id(id)
            .h(r(26.))
            .flex_shrink_0()
            .px(r(12.))
            .gap(r(8.))
            .items_center()
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .when(self.shown == shown, |s| s.bg(chosen))
            .child(icon(name).size(r(14.)).text_color(theme::hex(colors.icon)))
            .child(label)
            .on_click(cx.listener(move |this, _, window, cx| this.show(shown.clone(), window, cx)))
    }

    /// The branch at the foot of the left column, with what can be done to it.
    fn branch_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let seen = self.seen.as_ref()?;
        let this = cx.entity();
        let current = seen.status.branch.clone();
        let branches = seen.branches.clone();
        let merging = seen.merging;
        Some(
            Button::new("git-branch")
                .ghost()
                .xsmall()
                .dropdown_caret(true)
                .disabled(self.task.is_some())
                .child(
                    h_flex()
                        .gap(r(6.))
                        .items_center()
                        .child(icon("git-branch").size(r(14.)))
                        .child(SharedString::from(current.clone())),
                )
                .dropdown_menu(move |mut menu, window, cx| {
                    for name in &branches {
                        let (this, target) = (this.clone(), name.clone());
                        menu = menu.item(bruno::choice(name.clone(), *name == current).on_click(
                            move |_, window, cx| {
                                let action = Action::Switch(target.clone(), false);
                                this.update(cx, |this, cx| this.run(Some(action), window, cx))
                            },
                        ));
                    }
                    let new = this.clone();
                    menu = menu.separator().item(bruno::item("New branch…").on_click(
                        move |_, window, cx| {
                            let this = new.clone();
                            dialogs::questions(
                                "New branch",
                                vec!["Branch name".to_string()],
                                "Create",
                                window,
                                cx,
                                move |answers, window, cx| {
                                    if let Some((_, name)) = answers.into_iter().next() {
                                        let action = Action::Switch(name, true);
                                        this.update(cx, |this, cx| {
                                            this.run(Some(action), window, cx)
                                        });
                                    }
                                },
                            );
                        },
                    ));
                    let others: Vec<String> = branches
                        .iter()
                        .filter(|name| **name != current)
                        .cloned()
                        .collect();
                    if merging {
                        let this = this.clone();
                        menu =
                            menu.item(bruno::item("Abort merge").on_click(move |_, window, cx| {
                                this.update(cx, |this, cx| {
                                    this.run(Some(Action::AbortMerge), window, cx)
                                })
                            }));
                    } else if !others.is_empty() {
                        let this = this.clone();
                        menu =
                            menu.submenu("Merge into this", window, cx, move |mut menu, _, _| {
                                for name in &others {
                                    let (this, name) = (this.clone(), name.clone());
                                    menu = menu.item(bruno::item(name.clone()).on_click(
                                        move |_, window, cx| {
                                            let action = Action::Merge(name.clone());
                                            this.update(cx, |this, cx| {
                                                this.run(Some(action), window, cx)
                                            })
                                        },
                                    ));
                                }
                                menu
                            });
                    }
                    menu
                }),
        )
    }

    fn left(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme::colors(cx.theme().is_dark());
        let line = theme::hex(colors.border);
        let refresh = self
            .act("git-refresh", "refresh", cx)
            .tooltip("Refresh")
            .on_click(cx.listener(|this, _, window, cx| this.refresh(window, cx)));
        let commit = Button::new("git-commit")
            .primary()
            .small()
            .w_full()
            .label("Commit Changes")
            .disabled(self.task.is_some())
            .on_click(cx.listener(|this, _, window, cx| {
                let message = this.message.read(cx).value().to_string();
                this.run(Some(Action::Commit(message)), window, cx)
            }));
        let changes = self.changes_open.then(|| {
            v_flex()
                .id("git-changes")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(
                    v_flex()
                        .flex_shrink_0()
                        .px(r(10.))
                        .gap(r(6.))
                        .child(Input::new(&self.message).small())
                        .child(commit),
                )
                .children(self.list(true, cx))
                .children(self.list(false, cx))
        });
        v_flex()
            .w(r(244.))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(line)
            .child(
                h_flex()
                    .h(r(39.))
                    .flex_shrink_0()
                    .px(r(12.))
                    .gap(r(8.))
                    .items_center()
                    .border_b_1()
                    .border_color(line)
                    .child(icon("git-branch").size(r(14.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(SharedString::from(self.name.clone())),
                    )
                    .child(refresh),
            )
            .child(self.heading(
                "git-changes-head",
                "Changes",
                self.changes_open,
                cx,
                |this| this.changes_open = !this.changes_open,
            ))
            .children(changes)
            .when(!self.changes_open, |this| this.child(div().flex_1()))
            .child(
                v_flex()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(line)
                    .child(
                        self.heading("git-links-head", "Links", self.links_open, cx, |this| {
                            this.links_open = !this.links_open
                        }),
                    )
                    .when(self.links_open, |this| {
                        this.child(self.link(
                            "git-commits",
                            "history",
                            "Commits",
                            Shown::Commits,
                            cx,
                        ))
                        .child(self.link("git-stashes", "box", "Stashes", Shown::Stashes, cx))
                        .child(self.link(
                            "git-remotes",
                            "world",
                            "Remotes",
                            Shown::Remote,
                            cx,
                        ))
                    }),
            )
            .child(
                h_flex()
                    .h(r(37.))
                    .flex_shrink_0()
                    .px(r(8.))
                    .items_center()
                    .border_t_1()
                    .border_color(line)
                    .children(self.branch_menu(cx)),
            )
    }

    /// A centred card with a round icon, as the Git UI's empty states are.
    fn card(&self, title: &'static str, text: impl Into<SharedString>, cx: &App) -> gpui::Div {
        let colors = theme::colors(cx.theme().is_dark());
        let text: SharedString = text.into();
        v_flex()
            .w(r(500.))
            .max_w_full()
            .p(r(24.))
            .gap(r(12.))
            .items_center()
            .border_1()
            .border_color(theme::hex(colors.border))
            .rounded(r(8.))
            .child(
                h_flex()
                    .size(r(64.))
                    .justify_center()
                    .items_center()
                    .rounded_full()
                    .bg(theme::hex(colors.sidebar))
                    .child(icon("git-branch").size(r(28.))),
            )
            .child(
                div()
                    .text_size(r(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(
                div()
                    .text_center()
                    .text_size(r(14.))
                    .text_color(theme::hex(colors.muted))
                    .child(text),
            )
    }

    fn terminal_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new("git-terminal")
            .outline()
            .small()
            .label("Open Terminal")
            .on_click(cx.listener(|_, _, _, cx| cx.emit(OpenTerminal)))
    }

    fn remote_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(seen) = &self.seen else {
            return div().into_any_element();
        };
        let colors = theme::colors(cx.theme().is_dark());
        let muted = theme::hex(colors.muted);
        let line = theme::hex(colors.table_border);
        let mono = cx.theme().mono_font_family.clone();
        let busy = self.task.is_some();
        let connect = Button::new("git-connect")
            .primary()
            .small()
            .label("Connect")
            .disabled(busy)
            .on_click(cx.listener(|this, _, window, cx| {
                let address = this.address.read(cx).value().to_string();
                if !address.trim().is_empty() {
                    this.run(Some(Action::SetRemote(address)), window, cx)
                }
            }));
        let connect_row = h_flex()
            .w_full()
            .gap(r(8.))
            .child(div().flex_1().child(Input::new(&self.address).small()))
            .child(connect);
        let Some(address) = seen.remote.clone() else {
            let commands = [
                (
                    "git remote add origin <url>",
                    "Connect to remote repository",
                ),
                ("git commit -m \"message\"", "Commit changes"),
                (
                    "git push origin <branch>",
                    "Push changes to remote repository",
                ),
            ];
            let commands = commands
                .into_iter()
                .enumerate()
                .map(|(index, (command, what))| {
                    h_flex()
                        .w_full()
                        .px(r(8.))
                        .py(r(6.))
                        .items_center()
                        .border_1()
                        .border_color(line)
                        .rounded(r(4.))
                        .child(
                            v_flex()
                                .flex_1()
                                .child(div().font_family(mono.clone()).child(command))
                                .child(
                                    div()
                                        .text_size(r(theme::TINY))
                                        .text_color(muted)
                                        .child(what),
                                ),
                        )
                        .child(
                            Button::new(("git-copy", index))
                                .ghost()
                                .xsmall()
                                .child(icon("copy").size(r(14.)))
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        command.to_string(),
                                    ))
                                }),
                        )
                });
            return self
                .card(
                    "Local Repository",
                    "Your collection is tracked by Git locally. No remote repository is connected \
                     yet.",
                    cx,
                )
                .child(connect_row)
                .children(commands.collect::<Vec<_>>())
                .child(self.terminal_button(cx))
                .into_any_element();
        };
        let status = &seen.status;
        let sync = match &status.upstream {
            Some(_) => format!("{} to push, {} to pull", status.ahead, status.behind),
            None => "This branch has not been pushed yet.".to_string(),
        };
        let buttons = h_flex()
            .gap(r(8.))
            .child(Self::runs(
                Button::new("git-pull")
                    .outline()
                    .small()
                    .label("Pull")
                    .disabled(busy),
                || Action::Pull,
                cx,
            ))
            .child(Self::runs(
                Button::new("git-push")
                    .primary()
                    .small()
                    .label("Push")
                    .disabled(busy),
                || Action::Push,
                cx,
            ))
            .child(Self::runs(
                Button::new("git-disconnect")
                    .ghost()
                    .small()
                    .label("Disconnect")
                    .disabled(busy),
                || Action::SetRemote(String::new()),
                cx,
            ))
            .child(self.terminal_button(cx));
        self.card("Remote Repository", address, cx)
            .child(div().text_color(muted).child(sync))
            .child(buttons)
            .into_any_element()
    }

    fn right(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = cx.theme().is_dark();
        let colors = theme::colors(dark);
        let line = theme::hex(colors.border);
        let muted = theme::hex(colors.muted);
        let mono = cx.theme().mono_font_family.clone();
        let red = theme::status_color(500, dark);

        let note = self.note.clone().map(|(text, failed)| {
            let sign_in = failed && wants_sign_in(&text);
            v_flex()
                .flex_shrink_0()
                .px(r(16.))
                .py(r(8.))
                .gap(r(6.))
                .border_b_1()
                .border_color(line)
                .child(
                    div()
                        .id("git-note")
                        .max_h(r(90.))
                        .overflow_y_scroll()
                        .text_color(if failed { red } else { muted })
                        .child(SharedString::from(text)),
                )
                .when(sign_in, |this| {
                    this.child(
                        "Git needs you to sign in, and asks only in a terminal. Open one and run \
                         the command there.",
                    )
                    .child(h_flex().child(self.terminal_button(cx)))
                })
        });
        let identity = self.need_identity.then(|| {
            let save = Button::new("git-identity")
                .primary()
                .small()
                .label("Save")
                .on_click(cx.listener(|this, _, window, cx| {
                    let name = this.author.read(cx).value().to_string();
                    let email = this.email.read(cx).value().to_string();
                    this.run(Some(Action::Identity(name, email)), window, cx)
                }));
            h_flex()
                .flex_shrink_0()
                .px(r(16.))
                .py(r(8.))
                .gap(r(8.))
                .items_center()
                .border_b_1()
                .border_color(line)
                .child("Who are the commits by?")
                .child(div().w(r(160.)).child(Input::new(&self.author).small()))
                .child(div().w(r(200.)).child(Input::new(&self.email).small()))
                .child(save)
        });
        let centred = |child: AnyElement| {
            v_flex()
                .id("git-page")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .items_center()
                .p(r(12.))
                .child(child)
                .into_any_element()
        };
        let rows = |empty: &'static str, lines: &[String]| {
            v_flex()
                .id("git-lines")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .when(lines.is_empty(), |this| {
                    this.child(div().p(r(16.)).text_color(muted).child(empty))
                })
                .children(lines.iter().map(|text| {
                    div()
                        .flex_shrink_0()
                        .px(r(16.))
                        .py(r(4.))
                        .border_b_1()
                        .border_color(theme::hex(colors.table_border))
                        .font_family(mono.clone())
                        .child(SharedString::from(text.clone()))
                }))
                .into_any_element()
        };
        let content = match (&self.shown, &self.seen) {
            (Shown::Remote, _) => centred(self.remote_view(cx)),
            (Shown::File(path, _), _) => v_flex()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .flex_shrink_0()
                        .px(r(16.))
                        .py(r(8.))
                        .child(SharedString::from(path.clone())),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(Editor::new(&self.diff).readonly(true).h_full()),
                )
                .into_any_element(),
            (Shown::Commits, Some(seen)) => rows("No commits yet.", &seen.log),
            (Shown::Stashes, Some(seen)) => v_flex()
                .flex_1()
                .min_h_0()
                .child(
                    h_flex()
                        .flex_shrink_0()
                        .px(r(16.))
                        .py(r(8.))
                        .gap(r(8.))
                        .child(Self::runs(
                            Button::new("git-stash")
                                .outline()
                                .small()
                                .label("Stash changes")
                                .disabled(seen.status.changes.is_empty()),
                            || Action::Stash,
                            cx,
                        ))
                        .child(Self::runs(
                            Button::new("git-stash-pop")
                                .outline()
                                .small()
                                .label("Apply latest")
                                .disabled(seen.stashes.is_empty()),
                            || Action::StashPop,
                            cx,
                        )),
                )
                .child(rows("No stashes.", &seen.stashes))
                .into_any_element(),
            _ => div().into_any_element(),
        };
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .children(note)
            .children(identity)
            .child(content)
    }
}

impl Render for GitView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = theme::colors(cx.theme().is_dark());
        let root = div()
            .size_full()
            .text_size(r(theme::TEXT))
            .text_color(theme::hex(colors.foreground));
        if self.seen.is_some() {
            return root.child(
                h_flex()
                    .size_full()
                    .items_start()
                    .child(self.left(cx))
                    .child(self.right(cx)),
            );
        }
        let muted = theme::hex(colors.muted);
        let content = if self.no_repository {
            self.card(
                "Initialize Git Repository",
                "Start tracking your changes with Git. Initialize a new repository to enable \
                 version control.",
                cx,
            )
            .child(Self::runs(
                Button::new("git-init")
                    .outline()
                    .label("Initialize Git")
                    .disabled(self.task.is_some()),
                || Action::Init,
                cx,
            ))
            .into_any_element()
        } else {
            div().text_color(muted).child("Reading…").into_any_element()
        };
        root.child(
            v_flex()
                .size_full()
                .justify_center()
                .items_center()
                .gap(r(8.))
                .child(content)
                .children(
                    self.note
                        .clone()
                        .filter(|(_, failed)| *failed)
                        .map(|(text, _)| {
                            div()
                                .px(r(16.))
                                .text_color(theme::status_color(500, cx.theme().is_dark()))
                                .child(SharedString::from(text))
                        }),
                ),
        )
    }
}
