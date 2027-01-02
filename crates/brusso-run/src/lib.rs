//! Everything between a collection on disk and a finished exchange: loading,
//! inherited settings, scripts, sending, tests and the collection runner.
//! There is no user interface here.

pub mod ai;
pub mod apps;
pub mod cli;
pub mod codegen;
pub mod collection;
pub mod config;
pub mod curl;
pub mod data;
pub mod discover;
pub mod docs;
pub mod draft;
pub mod edit;
pub mod examples;
mod exec;
pub mod format;
pub mod git;
pub mod graphql;
pub mod inherit;
pub mod mock;
pub mod network;
pub mod port;
pub mod protocols;
pub mod report;
mod runner;
pub mod save;
pub mod secrets;
pub mod serve;
pub mod yml;

pub use brusso_script::{Log, TestResult};
pub use exec::{prompt_names, Context, Outcome, Sent, State, Target, VariableInfo};
pub use runner::{requests_in, run_all, Progress, RunItem, RunOptions};

/// Windows' `CREATE_NO_WINDOW`.
#[cfg(windows)]
const NO_WINDOW: u32 = 0x0800_0000;
