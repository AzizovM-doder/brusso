//! The "Import" and "Export" windows. Paths can be typed, so both work where
//! the system has no file picker.

use crate::ui::bruno::BrunoDialog as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use brusso_run::{
    edit,
    port::{self, Imported},
};
use gpui::{
    div, px, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    h_flex,
    input::{Input, InputState},
    radio::Radio,
    v_flex, ActiveTheme as _, WindowExt as _,
};

use super::theme;

pub enum Done {
    /// A new collection was written here.
    Collection(PathBuf, Option<String>),
    /// Something changed in the open collection, or a file was exported.
    Note(String),
}

type Finished = Rc<dyn Fn(Done, &mut Window, &mut App)>;

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// What was typed, with `~` for the home folder.
fn path_of(input: &Entity<InputState>, cx: &App) -> Option<PathBuf> {
    let typed = input.read(cx).value().trim().to_string();
    match typed.as_str() {
        "" => None,
        "~" => Some(home()),
        _ => Some(
            typed
                .strip_prefix("~/")
                .map_or_else(|| PathBuf::from(&typed), |rest| home().join(rest)),
        ),
    }
}

fn summary(warnings: &[String]) -> Option<String> {
    (!warnings.is_empty()).then(|| format!("Imported; {}.", warnings.join("; ")))
}

fn set_path(input: &Entity<InputState>, path: &Path, window: &mut Window, cx: &mut App) {
    let text = path.display().to_string();
    input.update(cx, |input, cx| input.set_value(text, window, cx));
}

/// Puts what the system picker returns into `input`.
fn browse<V: 'static>(
    input: Entity<InputState>,
    directories: bool,
    window: &mut Window,
    cx: &mut Context<V>,
) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: !directories,
        directories,
        multiple: false,
        prompt: None,
    });
    cx.spawn_in(window, async move |this, cx| {
        let picked = paths.await;
        let _ = this.update_in(cx, |_, window, cx| match picked {
            Ok(Ok(Some(paths))) => {
                if let Some(path) = paths.first() {
                    set_path(&input, path, window, cx);
                }
            }
            Ok(Ok(None)) => {}
            _ => cx.notify(),
        });
    })
    .detach();
}

fn field<V: 'static>(
    id: &'static str,
    label: &'static str,
    input: &Entity<InputState>,
    pick: impl Fn(Entity<InputState>, &mut Window, &mut Context<V>) + 'static,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    let target = input.clone();
    v_flex()
        .child(div().pb_1().text_color(muted).child(label))
        .child(
            h_flex()
                .gap_2()
                .child(div().flex_1().min_w_0().child(Input::new(input)))
                .child(Button::new(id).outline().label("Browse…").on_click(
                    cx.listener(move |_, _, window, cx| pick(target.clone(), window, cx)),
                )),
        )
}

/// Asks the system where a new file goes.
fn browse_new<V: 'static>(input: Entity<InputState>, window: &mut Window, cx: &mut Context<V>) {
    let current = path_of(&input, cx).unwrap_or_else(home);
    let folder = current.parent().map(Path::to_path_buf).unwrap_or_else(home);
    let name = current
        .file_name()
        .map(|n| n.to_string_lossy().into_owned());
    let picked = cx.prompt_for_new_path(&folder, name.as_deref());
    cx.spawn_in(window, async move |this, cx| {
        let picked = picked.await;
        let _ = this.update_in(cx, |_, window, cx| match picked {
            Ok(Ok(Some(path))) => set_path(&input, &path, window, cx),
            _ => cx.notify(),
        });
    })
    .detach();
}

fn error_line<V>(error: &Option<String>, cx: &mut Context<V>) -> Option<impl IntoElement> {
    let dark = cx.theme().is_dark();
    error.clone().map(|error| {
        div()
            .id("port-error")
            .max_h(px(80.))
            .overflow_y_scroll()
            .text_color(theme::status_color(500, dark))
            .child(SharedString::from(error))
    })
}

struct Import {
    /// The open collection, which environment files go into.
    root: Option<PathBuf>,
    file: Entity<InputState>,
    folder: Entity<InputState>,
    error: Option<String>,
    finished: Finished,
}

impl Import {
    fn run(&mut self, cx: &App) -> Result<Done, String> {
        let file = path_of(&self.file, cx).ok_or("Choose the file to import.")?;
        match port::read(&file)? {
            Imported::Collection(collection) => {
                let folder = path_of(&self.folder, cx)
                    .filter(|f| f.is_dir())
                    .ok_or("Choose an existing folder for the new collection.")?;
                let root = port::write(&folder, &collection).map_err(|e| e.to_string())?;
                Ok(Done::Collection(root, summary(&collection.warnings)))
            }
            Imported::Environment(environment, warnings) => {
                let root = self
                    .root
                    .as_ref()
                    .ok_or("Open a collection first: the environment goes into it.")?;
                let target =
                    edit::environment_file(root, &environment.name).map_err(|e| e.to_string())?;
                if target.exists() {
                    return Err(format!(
                        "The environment `{}` already exists.",
                        environment.name
                    ));
                }
                edit::save_environment(
                    root,
                    &environment.name,
                    &environment.variables,
                    &environment.secrets,
                )
                .map_err(|e| e.to_string())?;
                Ok(Done::Note(summary(&warnings).unwrap_or_else(|| {
                    format!("Environment `{}` imported.", environment.name)
                })))
            }
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.run(cx) {
            Ok(done) => {
                window.close_dialog(cx);
                let finished = self.finished.clone();
                window.defer(cx, move |window, cx| finished(done, window, cx));
            }
            Err(error) => {
                self.error = Some(error);
                cx.notify();
            }
        }
    }
}

impl Render for Import {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .gap_3()
            .child(
                div().text_color(muted).child(
                    "Postman (collection, environment), OpenAPI / Swagger, Insomnia or WSDL.",
                ),
            )
            .child(field(
                "browse-file",
                "File",
                &self.file,
                |input, window, cx| browse(input, false, window, cx),
                cx,
            ))
            .child(field(
                "browse-folder",
                "Create the collection in",
                &self.folder,
                |input, window, cx| browse(input, true, window, cx),
                cx,
            ))
            .children(error_line(&self.error, cx))
    }
}

/// Opens the import window. `root` is the open collection, if any.
pub fn import(
    root: Option<PathBuf>,
    window: &mut Window,
    cx: &mut App,
    finished: impl Fn(Done, &mut Window, &mut App) + 'static,
) {
    let parent = root
        .as_deref()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or_else(home);
    let file = cx.new(|cx| InputState::new(window, cx).placeholder("~/Downloads/collection.json"));
    let folder = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder("Folder")
            .default_value(parent.display().to_string())
    });
    let form = cx.new(|_| Import {
        root,
        file: file.clone(),
        folder,
        error: None,
        finished: Rc::new(finished),
    });
    let body = form.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let form = body.clone();
        dialog
            .bruno("Import")
            .w(px(560.))
            .child(body.clone())
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("cancel")
                            .ghost()
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(Button::new("import").primary().label("Import").on_click(
                        move |_, window, cx| form.update(cx, |form, cx| form.submit(window, cx)),
                    )),
            )
    });
    file.update(cx, |file, cx| file.focus(window, cx));
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Postman,
    OpenApiYaml,
    OpenApiJson,
}

const TARGETS: [(Target, &str, &str); 3] = [
    (Target::Postman, "Postman", ".postman_collection.json"),
    (Target::OpenApiYaml, "OpenAPI (YAML)", ".openapi.yaml"),
    (Target::OpenApiJson, "OpenAPI (JSON)", ".openapi.json"),
];

struct Export {
    root: PathBuf,
    name: String,
    target: Target,
    file: Entity<InputState>,
    error: Option<String>,
    /// The path the user has been warned that it will be replaced.
    replace: Option<PathBuf>,
    finished: Finished,
}

impl Export {
    fn default_path(&self) -> PathBuf {
        let downloads = home().join("Downloads");
        let folder = if downloads.is_dir() {
            downloads
        } else {
            home()
        };
        let suffix = TARGETS
            .iter()
            .find(|(target, _, _)| *target == self.target)
            .map_or("", |(_, _, suffix)| suffix);
        folder.join(format!("{}{suffix}", self.name))
    }

    fn run(&mut self, cx: &App) -> Result<PathBuf, String> {
        let file = path_of(&self.file, cx).ok_or("Choose where to save.")?;
        if file.exists() && self.replace.as_ref() != Some(&file) {
            self.replace = Some(file);
            return Err("That file exists. Press Export again to replace it.".to_string());
        }
        let text = match self.target {
            Target::Postman => port::export_postman(&self.root),
            Target::OpenApiYaml => port::export_openapi(&self.root, true),
            Target::OpenApiJson => port::export_openapi(&self.root, false),
        }?;
        std::fs::write(&file, text).map_err(|e| format!("Not saved: {e}"))?;
        Ok(file)
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.run(cx) {
            Ok(file) => {
                window.close_dialog(cx);
                let done = Done::Note(format!("Exported to {}", file.display()));
                (self.finished.clone())(done, window, cx);
            }
            Err(error) => {
                self.error = Some(error);
                cx.notify();
            }
        }
    }
}

impl Render for Export {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .gap_3()
            .child(h_flex().gap_4().children(TARGETS.iter().enumerate().map(
                |(i, &(target, label, _))| {
                    Radio::new(("target", i))
                        .label(label)
                        .checked(self.target == target)
                        .on_click(cx.listener(move |this, _: &bool, window, cx| {
                            this.target = target;
                            this.error = None;
                            let path = this.default_path();
                            set_path(&this.file, &path, window, cx);
                            cx.notify();
                        }))
                },
            )))
            .child(field(
                "browse-target",
                "Save as",
                &self.file,
                browse_new,
                cx,
            ))
            .child(
                div()
                    .text_color(muted)
                    .child("The file holds the collection's tokens and passwords as written."),
            )
            .children(error_line(&self.error, cx))
    }
}

/// Opens the export window for the collection in `root`.
pub fn export(
    root: PathBuf,
    name: String,
    window: &mut Window,
    cx: &mut App,
    finished: impl Fn(Done, &mut Window, &mut App) + 'static,
) {
    let name = edit::file_name(&name).unwrap_or_else(|_| "collection".to_string());
    let file = cx.new(|cx| InputState::new(window, cx).placeholder("File"));
    let form = cx.new(|_| Export {
        root,
        name,
        target: Target::Postman,
        file: file.clone(),
        error: None,
        replace: None,
        finished: Rc::new(finished),
    });
    let path = form.read(cx).default_path();
    set_path(&file, &path, window, cx);
    let body = form.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let form = body.clone();
        dialog
            .bruno("Export collection")
            .w(px(560.))
            .child(body.clone())
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("cancel")
                            .ghost()
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(Button::new("export").primary().label("Export").on_click(
                        move |_, window, cx| form.update(cx, |form, cx| form.submit(window, cx)),
                    )),
            )
    });
}
