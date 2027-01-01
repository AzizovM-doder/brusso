//! Turns a parsed `.bru` request into an HTTP exchange.
//!
//! [`prepare`] applies variables and produces a plain [`Request`];
//! [`Client::send`] runs it and measures the response. Futures need a Tokio
//! runtime.

pub mod auth;
mod client;
mod cookies;
pub mod grpc;
mod interpolate;
mod multipart;
mod network;
mod prepare;
mod socket;
mod tunnel;
mod util;

pub use auth::Auth;
pub use client::{
    Body, Client, ClientBuilder, HttpError, Options, Request, Response, StreamEvent, StreamListener,
};
pub use cookies::{CookieInfo, Cookies};
pub use interpolate::{interpolate, Interpolated, Variables};
pub use multipart::{Part, PartData};
pub use network::{
    identity_from_pem, identity_from_pkcs12, ClientCertificate, Network, ProxyChoice,
};
pub use prepare::{prepare, prepare_in, strip_json_comments, variables, PrepareError, Prepared};
pub use socket::{socket, SocketCommand, SocketEvent};
pub use util::{rs256, DYNAMIC_VARIABLES};
