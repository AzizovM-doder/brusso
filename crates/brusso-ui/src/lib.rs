//! Desktop UI for Brusso.
//!
//! The GPUI views live in [`ui`]; everything they compute (loading a
//! collection, editing a request, formatting a response) is plain Rust in the
//! other modules, so it is tested without a window.

pub mod collection;
pub mod draft;
pub mod response;
pub mod runner;
pub mod save;
pub mod ui;
