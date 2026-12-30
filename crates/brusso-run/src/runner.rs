//! The collection runner: every request of a folder, one after another.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Map, Value};

use crate::collection::{read_document, Item};
use crate::exec::{Context, Outcome};

/// Stops `setNextRequest` loops.
const MAX_STEPS: usize = 2000;

/// One request to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunItem {
    pub name: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    /// Pause between requests.
    pub delay: Duration,
    /// Stop at the first failure.
    pub bail: bool,
    /// How many times to run; 0 and 1 both run once. Ignored with `data`.
    pub iterations: usize,
    /// One iteration per row; a row's values are variables.
    pub data: Vec<Map<String, Value>>,
}

impl RunOptions {
    pub fn total_iterations(&self) -> usize {
        if self.data.is_empty() {
            self.iterations.max(1)
        } else {
            self.data.len()
        }
    }
}

/// Sent after every request.
#[derive(Debug, Clone)]
pub struct Progress {
    pub item: RunItem,
    pub outcome: Outcome,
    /// Counted from 0.
    pub iteration: usize,
    /// How long the request took, scripts included.
    pub duration: Duration,
}

/// The HTTP requests under `items`, in sidebar order. With `folder`, only
/// those inside it.
pub fn requests_in(items: &[Item], folder: Option<&Path>) -> Vec<RunItem> {
    let mut found = Vec::new();
    collect(items, folder, &mut found);
    found
}

fn collect(items: &[Item], folder: Option<&Path>, found: &mut Vec<RunItem>) {
    for item in items {
        match item {
            Item::Folder(f) => collect(&f.items, folder, found),
            Item::Request(r) => {
                let inside = folder.is_none_or(|folder| r.path.starts_with(folder));
                if inside && r.method.is_some() {
                    found.push(RunItem {
                        name: r.name.clone(),
                        path: r.path.clone(),
                    });
                }
            }
        }
    }
}

/// Runs `items`, once per iteration, until the end, a script stops the run, or
/// `cancel` is set.
pub async fn run_all(
    context: &Context,
    items: &[RunItem],
    options: &RunOptions,
    cancel: &AtomicBool,
    mut report: impl FnMut(Progress) + Send,
) {
    let total = options.total_iterations();
    let mut context = context.clone();
    let mut first = true;
    'run: for iteration in 0..total {
        context.iteration = Some((iteration, total));
        context
            .state
            .set_data(options.data.get(iteration).cloned().unwrap_or_default());
        let mut index = 0;
        for _ in 0..MAX_STEPS {
            let Some(item) = items.get(index) else { break };
            if cancel.load(Ordering::Relaxed) {
                break 'run;
            }
            if !first && !options.delay.is_zero() {
                tokio::time::sleep(options.delay).await;
            }
            first = false;
            let started = Instant::now();
            let outcome = match read_document(&item.path) {
                Ok(document) => context.execute(&item.path, &document).await,
                Err(error) => Outcome {
                    error: Some(error),
                    ..Outcome::default()
                },
            };
            let next = outcome.next.clone();
            let stop = outcome.stop || (options.bail && !outcome.passed());
            report(Progress {
                item: item.clone(),
                outcome,
                iteration,
                duration: started.elapsed(),
            });
            if stop {
                break 'run;
            }
            index = match next {
                None => index + 1,
                // `setNextRequest(null)` ends this iteration.
                Some(None) => break,
                Some(Some(name)) => match items.iter().position(|i| i.name == name) {
                    Some(found) => found,
                    None => break,
                },
            };
        }
    }
    context.state.set_data(Map::new());
}
