//! The collection runner: every request of a folder, one after another.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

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
}

/// Sent after every request.
#[derive(Debug, Clone)]
pub struct Progress {
    pub item: RunItem,
    pub outcome: Outcome,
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

/// Runs `items` until the end, a script stops the run, or `cancel` is set.
pub async fn run_all(
    context: &Context,
    items: &[RunItem],
    options: &RunOptions,
    cancel: &AtomicBool,
    mut report: impl FnMut(Progress) + Send,
) {
    let mut index = 0;
    for step in 0..MAX_STEPS {
        let Some(item) = items.get(index) else { break };
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if step > 0 && !options.delay.is_zero() {
            tokio::time::sleep(options.delay).await;
        }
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
        });
        if stop {
            break;
        }
        index = match next {
            None => index + 1,
            Some(None) => break,
            Some(Some(name)) => match items.iter().position(|i| i.name == name) {
                Some(found) => found,
                None => break,
            },
        };
    }
}
