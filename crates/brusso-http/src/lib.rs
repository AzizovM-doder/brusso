//! Turns a parsed `.bru` request into an HTTP exchange.
//!
//! [`prepare`] applies variables and produces a plain [`Request`];
//! [`Client::send`] runs it and measures the response. Futures need a Tokio
//! runtime.

mod client;
mod interpolate;
mod multipart;
mod prepare;

pub use client::{Body, Client, ClientBuilder, HttpError, Request, Response};
pub use interpolate::{interpolate, Interpolated, Variables};
pub use multipart::{Part, PartData};
pub use prepare::{prepare, prepare_in, variables, PrepareError, Prepared};
