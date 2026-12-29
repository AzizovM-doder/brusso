use std::time::{Duration, Instant};

use crate::multipart::{self, Part};

/// A fully resolved request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub url: String,
    /// In sending order; a name may appear more than once.
    pub headers: Vec<(String, String)>,
    pub body: Option<Body>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    Bytes(Vec<u8>),
    /// `multipart/form-data`. The `content-type` header must name the same
    /// boundary.
    Multipart {
        boundary: String,
        parts: Vec<Part>,
    },
}

#[derive(Debug, Clone)]
pub struct Response {
    pub status: u16,
    /// The standard reason phrase, e.g. `Not Found`; empty for unknown codes.
    pub status_text: String,
    pub headers: Vec<(String, String)>,
    /// The body after any gzip, deflate or brotli decoding.
    pub body: Vec<u8>,
    /// From sending the request until the last body byte arrived.
    pub elapsed: Duration,
    /// The URL that answered, after redirects.
    pub url: String,
}

impl Response {
    pub fn elapsed_ms(&self) -> u128 {
        self.elapsed.as_millis()
    }

    /// Size of the decoded body in bytes.
    pub fn size(&self) -> usize {
        self.body.len()
    }

    pub fn text(&self) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(&self.body)
    }

    /// The first header called `name`, ignoring case.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum HttpError {
    #[error("invalid HTTP method `{0}`")]
    Method(String),
    #[error("invalid header `{0}`")]
    Header(String),
    #[error("cannot read file `{path}`: {reason}")]
    File { path: String, reason: String },
    #[error("request failed: {}", describe(.0))]
    Transport(#[from] reqwest::Error),
}

/// reqwest hides the useful part (refused, DNS, TLS) in the source chain.
fn describe(error: &dyn std::error::Error) -> String {
    let mut message = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    message
}

#[derive(Debug, Clone, Default)]
pub struct ClientBuilder {
    timeout: Option<Duration>,
    no_proxy: bool,
}

impl ClientBuilder {
    /// Limit for the whole exchange. There is none by default.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Ignore the system and environment proxy settings.
    pub fn no_proxy(mut self) -> Self {
        self.no_proxy = true;
        self
    }

    pub fn build(self) -> Result<Client, HttpError> {
        let mut builder =
            reqwest::Client::builder().user_agent(concat!("brusso/", env!("CARGO_PKG_VERSION")));
        if let Some(timeout) = self.timeout {
            builder = builder.timeout(timeout);
        }
        if self.no_proxy {
            builder = builder.no_proxy();
        }
        Ok(Client {
            inner: builder.build()?,
        })
    }
}

/// Sends requests, reusing connections between them.
#[derive(Debug, Clone)]
pub struct Client {
    inner: reqwest::Client,
}

impl Client {
    pub fn new() -> Result<Self, HttpError> {
        Self::builder().build()
    }

    pub fn builder() -> ClientBuilder {
        ClientBuilder::default()
    }

    pub async fn send(&self, request: &Request) -> Result<Response, HttpError> {
        let method = reqwest::Method::from_bytes(request.method.as_bytes())
            .map_err(|_| HttpError::Method(request.method.clone()))?;

        let mut headers = reqwest::header::HeaderMap::new();
        for (name, value) in &request.headers {
            let invalid = || HttpError::Header(name.clone());
            headers.append(
                reqwest::header::HeaderName::from_bytes(name.as_bytes()).map_err(|_| invalid())?,
                reqwest::header::HeaderValue::from_str(value).map_err(|_| invalid())?,
            );
        }

        let mut builder = self.inner.request(method, &request.url).headers(headers);
        match &request.body {
            Some(Body::Bytes(bytes)) => builder = builder.body(bytes.clone()),
            Some(Body::Multipart { boundary, parts }) => {
                builder = builder.body(multipart::encode(boundary, parts).await?);
            }
            None => {}
        }

        let started = Instant::now();
        let response = builder.send().await?;
        let status = response.status();
        let url = response.url().to_string();
        let headers = response
            .headers()
            .iter()
            .map(|(name, value)| {
                (
                    name.to_string(),
                    String::from_utf8_lossy(value.as_bytes()).into_owned(),
                )
            })
            .collect();
        let body = response.bytes().await?.to_vec();

        Ok(Response {
            status: status.as_u16(),
            status_text: status.canonical_reason().unwrap_or_default().to_string(),
            headers,
            body,
            elapsed: started.elapsed(),
            url,
        })
    }
}
