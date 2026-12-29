//! Turns a parsed `.bru` request into an HTTP exchange.
//!
//! [`prepare`] applies variables and produces a plain [`Request`];
//! [`Client::send`] runs it and measures the response. Futures need a Tokio
//! runtime.

mod client;
mod interpolate;
mod prepare;

pub use client::{Client, ClientBuilder, HttpError, Request, Response};
pub use interpolate::{interpolate, Interpolated, Variables};
pub use prepare::{prepare, variables, PrepareError, Prepared};
