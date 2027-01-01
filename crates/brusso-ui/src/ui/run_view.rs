//! The collection runner.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use brusso_run::{
    collection::Collection,
    data,
    report::{self, ReportOptions},
    requests_in, run_all, Progress, RunOptions,
};
use gpui::{
    div, prelude::FluentBuilder as _, px, AppContext as _, Context, Entity, EventEmitter,
    InteractiveElement as _, IntoElement, ParentElement as _, PathPromptOptions, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Task, Window,
};
use gpui_component::{
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputState},
    v_flex, ActiveTheme as _, IconName, Sizable as _,
};

use super::{session::Session, theme};
use crate::{response, runner};

/// The user wants to see a request.
pub struct Open(pub PathBuf);

pub struct RunView {
    session: Entity<Session>,
    /// Only this folder; `None` runs the collection.
    folder: Option<PathBuf>,
    bail: bool,
    total: usize,
    results: Vec<Progress>,
    cancel: Arc<AtomicBool>,
    /// Dropping it stops the run.
    task: Option<Task<()>>,
    error: Option<String>,
    /// A CSV or JSON file with one iteration per row.
    data: Entity<InputState>,
    iterations: Entity<InputState>,
    /// What the last run's reports mask.
    masking: ReportOptions,
    root: PathBuf,
    /// Says where a report went.
    note: Option<String>,
}

impl EventEmitter<Open> for RunView {}

impl RunView {
    pub fn new(session: Entity<Session>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let data = cx
            .new(|cx| InputState::new(window, cx).placeholder("CSV or JSON data file (optional)"));
        let iterations = cx.new(|cx| InputState::new(window, cx).placeholder("1"));
        RunView {
            data,
            iterations,
            masking: ReportOptions::default(),
            root: PathBuf::new(),
            note: None,
            session,
            folder: None,
            bail: false,
            total: 0,
            results: Vec::new(),
            cancel: Arc::default(),
            task: None,
            error: None,
        }
    }

    /// Picks what the next run covers and forgets the last one.
    pub fn choose(&mut self, folder: Option<PathBuf>, cx: &mut Context<Self>) {
        self.stop();
        self.folder = folder;
        self.results.clear();
        self.total = 0;
        self.error = None;
        self.note = None;
        cx.notify();
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = paths.await;
            let _ = this.update_in(cx, |this, window, cx| match picked {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.first() {
                        let text = path.display().to_string();
                        this.data
                            .update(cx, |input, cx| input.set_value(text, window, cx));
                    }
                }
                Ok(Ok(None)) => {}
                _ => {
                    this.note =
                        Some("The file dialog is not available; type the path.".to_string());
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Writes a report of the results on screen where the user says.
    fn save_report(&mut self, extension: &'static str, cx: &mut Context<Self>) {
        let text = match extension {
            "json" => report::json(&self.results, &self.root, &self.masking),
            "xml" => report::junit(&self.results, &self.root, &self.masking),
            _ => report::html(&self.results, &self.root, &self.masking),
        };
        let folder = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        let path = cx.prompt_for_new_path(&folder, Some(&format!("report.{extension}")));
        cx.spawn(async move |this, cx| {
            let note = match path.await {
                Ok(Ok(Some(path))) => match std::fs::write(&path, text) {
                    Ok(()) => format!("Saved to {}", path.display()),
                    Err(error) => format!("Not saved: {error}"),
                },
                Ok(Ok(None)) => return,
                _ => "The file dialog is not available".to_string(),
            };
            let _ = this.update(cx, |this, cx| {
                this.note = Some(note);
                cx.notify();
            });
        })
        .detach();
    }

    fn stop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.task = None;
    }

    pub fn run(&mut self, cx: &mut Context<Self>) {
        self.stop();
        self.results.clear();
        self.error = None;
        self.note = None;
        let data_path = self.data.read(cx).value().trim().to_string();
        let count = self.iterations.read(cx).value().trim().to_string();
        let rows = match data_path.as_str() {
            "" => Ok(Vec::new()),
            path => data::load(path.as_ref()),
        };
        let iterations = match count.as_str() {
            "" => Ok(1),
            count => count
                .parse::<usize>()
                .ok()
                .filter(|n| (1..=1000).contains(n))
                .ok_or_else(|| "Iterations must be a number from 1 to 1000.".to_string()),
        };
        let (rows, iterations) = match (rows, iterations) {
            (Ok(rows), Ok(iterations)) => (rows, iterations),
            (Err(error), _) | (_, Err(error)) => {
                self.error = Some(error);
                self.total = 0;
                cx.notify();
                return;
            }
        };
        let session = self.session.read(cx);
        let options = RunOptions {
            delay: Duration::from_millis(session.settings.runner_delay_ms),
            bail: self.bail,
            iterations,
            data: rows,
        };
        let context = session.context();
        let Some(collection) = session
            .root
            .as_ref()
            .and_then(|root| Collection::open(root).ok())
        else {
            self.error = Some("Open a collection first.".to_string());
            cx.notify();
            return;
        };
        let items = requests_in(&collection.items, self.folder.as_deref());
        self.total = items.len() * options.total_iterations();
        self.root = collection.root.clone();
        if let Ok(context) = &context {
            self.masking = ReportOptions::for_context(context);
        }
        self.cancel = Arc::default();
        let cancel = self.cancel.clone();
        let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
        let started = context.and_then(|context| {
            runner::spawn(async move {
                run_all(&context, &items, &options, &cancel, |progress| {
                    let _ = sender.send(progress);
                })
                .await
            })
        });
        match started {
            Err(error) => self.error = Some(error),
            Ok(in_flight) => {
                self.task = Some(cx.spawn(async move |this, cx| {
                    while let Some(progress) = receiver.recv().await {
                        let updated = this.update(cx, |this, cx| {
                            this.session.update(cx, |session, cx| {
                                session.trace.record(&progress.outcome);
                                cx.notify();
                            });
                            this.results.push(progress);
                            cx.notify();
                        });
                        if updated.is_err() {
                            return;
                        }
                    }
                    let _ = in_flight.await;
                    let _ = this.update(cx, |this, cx| {
                        this.task = None;
                        cx.notify();
                    });
                }));
            }
        }
        cx.notify();
    }
}

impl Render for RunView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let border = cx.theme().border;
        let dark = cx.theme().is_dark();
        let green = theme::status_color(200, dark);
        let red = theme::status_color(500, dark);
        let running = self.task.is_some();

        let scope = self
            .folder
            .as_ref()
            .and_then(|f| f.file_name())
            .map_or_else(
                || "whole collection".to_string(),
                |n| format!("folder {}", n.to_string_lossy()),
            );
        let skipped = self.results.iter().filter(|p| p.outcome.skipped).count();
        let passed = self
            .results
            .iter()
            .filter(|p| !p.outcome.skipped && p.outcome.passed())
            .count();
        let failed = self.results.len() - passed - skipped;

        let header = h_flex()
            .p_3()
            .gap_3()
            .items_center()
            .border_b_1()
            .border_color(border)
            .child(format!("Runner: {scope}"))
            .child(if running {
                Button::new("stop")
                    .outline()
                    .small()
                    .label("Stop")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.stop();
                        cx.notify();
                    }))
            } else {
                Button::new("run")
                    .primary()
                    .small()
                    .icon(IconName::Play)
                    .label("Run")
                    .on_click(cx.listener(|this, _, _, cx| this.run(cx)))
            })
            .child(
                Checkbox::new("bail")
                    .label("Stop at the first failure")
                    .checked(self.bail)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.bail = *checked;
                        cx.notify();
                    })),
            )
            .when(!self.results.is_empty(), |this| {
                this.child(div().text_color(muted).child(format!(
                    "{}/{} run",
                    self.results.len(),
                    self.total
                )))
                .child(div().text_color(green).child(format!("{passed} passed")))
                .child(div().text_color(red).child(format!("{failed} failed")))
                .child(div().text_color(muted).child(format!("{skipped} skipped")))
            });

        let settings = h_flex()
            .px_3()
            .py_2()
            .gap_2()
            .items_center()
            .border_b_1()
            .border_color(border)
            .child(div().w(px(300.)).child(Input::new(&self.data).small()))
            .child(
                Button::new("browse")
                    .outline()
                    .small()
                    .label("Browse…")
                    .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
            )
            .child(div().text_color(muted).child("Iterations"))
            .child(div().w(px(70.)).child(Input::new(&self.iterations).small()))
            .child(div().flex_1())
            .when(!self.results.is_empty() && !running, |row| {
                row.child(div().text_color(muted).child("Save report:"))
                    .children([("JSON", "json"), ("JUnit", "xml"), ("HTML", "html")].map(
                        |(label, extension)| {
                            Button::new(extension)
                                .ghost()
                                .small()
                                .label(label)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.save_report(extension, cx)
                                }))
                        },
                    ))
            });
        let many = self.results.iter().any(|p| p.iteration > 0);

        let rows = self.results.iter().enumerate().map(|(index, progress)| {
            let outcome = &progress.outcome;
            let ok = outcome.passed();
            let method = outcome
                .sent
                .as_ref()
                .map(|s| s.method.clone())
                .unwrap_or_default();
            let summary = match &outcome.response {
                Some(r) => format!(
                    "{} · {}",
                    r.status,
                    response::format_duration(r.elapsed_ms())
                ),
                None if outcome.skipped => "skipped".to_string(),
                None => "not sent".to_string(),
            };
            let checks = outcome.results().count();
            let good = outcome.results().filter(|r| r.passed()).count();
            let problems = outcome
                .error
                .iter()
                .cloned()
                .chain(outcome.script_errors.iter().cloned())
                .chain(outcome.results().filter(|r| !r.passed()).map(|r| {
                    format!(
                        "{}: {}",
                        r.description,
                        r.error.as_deref().unwrap_or("failed")
                    )
                }))
                .map(|line| {
                    div()
                        .pl(px(76.))
                        .text_color(red)
                        .child(SharedString::from(line))
                });
            let path = progress.item.path.clone();
            let starts =
                many && (index == 0 || self.results[index - 1].iteration != progress.iteration);
            let heading = starts.then(|| {
                div()
                    .py_1()
                    .px_3()
                    .text_color(muted)
                    .child(format!("Iteration {}", progress.iteration + 1))
            });
            let row = v_flex()
                .id(("result", index))
                .py_1()
                .px_3()
                .cursor_pointer()
                .border_b_1()
                .border_color(border)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(Open(path.clone()))))
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .w(px(14.))
                                .text_color(if ok { green } else { red })
                                .child(if ok { "✓" } else { "✕" }),
                        )
                        .child(
                            div()
                                .w(px(48.))
                                .text_color(theme::method_color(&method, dark))
                                .child(match method.as_str() {
                                    "DELETE" => "DEL".to_string(),
                                    "OPTIONS" => "OPT".to_string(),
                                    other => other.chars().take(5).collect(),
                                }),
                        )
                        .child(div().flex_1().child(progress.item.name.clone()))
                        .when(checks > 0, |this| {
                            this.child(
                                div()
                                    .text_color(muted)
                                    .child(format!("{good}/{checks} checks")),
                            )
                        })
                        .child(div().text_color(muted).child(summary)),
                )
                .children(problems.collect::<Vec<_>>());
            v_flex().flex_shrink_0().children(heading).child(row)
        });

        v_flex()
            .size_full()
            .child(header)
            .child(settings)
            .children(
                self.note
                    .clone()
                    .map(|n| div().px_3().py_1().child(SharedString::from(n))),
            )
            .children(
                self.error
                    .clone()
                    .map(|e| div().p_3().text_color(red).child(SharedString::from(e))),
            )
            .when(self.results.is_empty() && !running, |this| {
                this.child(
                    div()
                        .p_3()
                        .text_color(muted)
                        .child("Press Run to send every request in order and check its tests."),
                )
            })
            .child(
                v_flex()
                    .id("results")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows.collect::<Vec<_>>()),
            )
    }
}
