use crate::cookies::Cookies;
use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};

use crate::auth::{self, Auth, Browser, Ntlm, OAuth2Error, Outgoing, TokenStore};
use crate::multipart::{self, Part};
use crate::network::{Network, ProxyChoice};
use crate::tunnel::{self, Proxy, Route};
use crate::util::{base64, unbase64};

/// A fully resolved request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub url: String,
    /// In sending order; a name may appear more than once.
    pub headers: Vec<(String, String)>,
    pub body: Option<Body>,
    /// Authentication applied while sending.
    pub auth: Option<Auth>,
    pub options: Options,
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
    /// A file sent as it is, read when the request is sent.
    File(PathBuf),
}

/// How one request is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Options {
    pub follow_redirects: bool,
    pub max_redirects: u32,
    pub timeout: Option<Duration>,
    /// Keep the credentials when a redirect leads to another origin.
    pub forward_authorization: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            follow_redirects: true,
            max_redirects: 5,
            timeout: None,
            forward_authorization: false,
        }
    }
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
    /// The headers of the last request, as far as Brusso set them.
    pub sent_headers: Vec<(String, String)>,
    /// The addresses that were redirected to, in order.
    pub redirects: Vec<String>,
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
    #[error("invalid URL `{0}`")]
    Url(String),
    #[error("cannot read file `{path}`: {reason}")]
    File { path: String, reason: String },
    #[error("authentication failed: {0}")]
    Auth(String),
    #[error(transparent)]
    OAuth2(#[from] OAuth2Error),
    #[error("client certificate: {0}")]
    Certificate(String),
    #[error("proxy: {0}")]
    Proxy(String),
    #[error("more than {0} redirects")]
    Redirects(u32),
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

/// What arrives while an event stream (`text/event-stream`) is open.
#[derive(Debug, Clone)]
pub enum StreamEvent {
    Opened {
        status: u16,
        status_text: String,
        headers: Vec<(String, String)>,
        url: String,
    },
    Data(Vec<u8>),
}

/// Told about a stream as it arrives.
pub type StreamListener = Arc<dyn Fn(StreamEvent) + Send + Sync>;

/// How much of a stream [`Response::body`] keeps.
const MAX_STREAM_KEPT: usize = 20 * 1024 * 1024;

#[derive(Clone)]
pub struct ClientBuilder {
    timeout: Option<Duration>,
    no_proxy: bool,
    proxy: Option<String>,
    verify_tls: bool,
    /// Extra certificate authorities, in PEM.
    authorities: Option<Vec<u8>>,
    cookies: bool,
    jar: Option<Arc<Cookies>>,
    browser: Browser,
}

impl Default for ClientBuilder {
    fn default() -> Self {
        ClientBuilder {
            timeout: None,
            no_proxy: false,
            proxy: None,
            verify_tls: true,
            authorities: None,
            cookies: true,
            jar: None,
            browser: Arc::new(open_in_browser),
        }
    }
}

/// Hands an address to the system's browser.
fn open_in_browser(url: &str) {
    let (program, first): (&str, &[&str]) = if cfg!(target_os = "macos") {
        ("open", &[])
    } else if cfg!(target_os = "windows") {
        ("rundll32", &["url.dll,FileProtocolHandler"])
    } else {
        ("xdg-open", &[])
    };
    if let Ok(mut child) = std::process::Command::new(program)
        .args(first)
        .arg(url)
        .spawn()
    {
        std::thread::spawn(move || child.wait());
    } else {
        eprintln!("brusso: open this address to sign in: {url}");
    }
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

    /// Send everything through this proxy.
    pub fn proxy(mut self, url: impl Into<String>) -> Self {
        self.proxy = Some(url.into());
        self
    }

    /// Whether server certificates are checked. On by default.
    pub fn verify_tls(mut self, verify: bool) -> Self {
        self.verify_tls = verify;
        self
    }

    /// Also trust the certificate authorities in this PEM bundle.
    pub fn authorities(mut self, pem: Vec<u8>) -> Self {
        self.authorities = Some(pem);
        self
    }

    /// Whether cookies are kept and sent back. On by default.
    pub fn cookies(mut self, cookies: bool) -> Self {
        self.cookies = cookies;
        self
    }

    /// Keep cookies in `jar` instead of a new one, unless cookies are off.
    pub fn jar(mut self, jar: Arc<Cookies>) -> Self {
        self.jar = Some(jar);
        self
    }

    /// How an OAuth 2 sign-in page is opened.
    pub fn browser(mut self, open: Browser) -> Self {
        self.browser = open;
        self
    }

    fn http(&self, jar: &Option<Arc<Cookies>>) -> Result<reqwest::ClientBuilder, HttpError> {
        // Redirects are followed by `Client::send`, which signs every hop.
        let mut builder = reqwest::Client::builder()
            .user_agent(concat!("brusso/", env!("CARGO_PKG_VERSION")))
            .redirect(reqwest::redirect::Policy::none());
        if let Some(timeout) = self.timeout {
            builder = builder.timeout(timeout);
        }
        if self.no_proxy {
            builder = builder.no_proxy();
        } else if let Some(proxy) = &self.proxy {
            builder = builder.proxy(reqwest::Proxy::all(proxy)?);
        }
        if let Some(pem) = &self.authorities {
            builder = builder.tls_certs_merge(reqwest::Certificate::from_pem_bundle(pem)?);
        }
        if !self.verify_tls {
            builder = builder.tls_danger_accept_invalid_certs(true);
        }
        if let Some(jar) = jar {
            builder = builder.cookie_provider(jar.clone());
        }
        Ok(builder)
    }

    pub fn build(self) -> Result<Client, HttpError> {
        let jar = self.cookies.then(|| self.jar.clone().unwrap_or_default());
        Ok(Client {
            inner: self.http(&jar)?.build()?,
            jar,
            tokens: TokenStore::default(),
            options: self,
            network: Arc::default(),
            special: Arc::default(),
        })
    }
}

/// Sends requests, reusing connections between them.
#[derive(Clone)]
pub struct Client {
    inner: reqwest::Client,
    jar: Option<Arc<Cookies>>,
    tokens: TokenStore,
    options: ClientBuilder,
    /// The collection's certificates and proxy.
    network: Arc<Network>,
    /// Connection pools for requests that need a certificate or another proxy.
    special: Arc<Mutex<HashMap<SpecialKey, reqwest::Client>>>,
}

type SpecialKey = (Option<Vec<u8>>, ProxyChoice);

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Client")
    }
}

/// What a single exchange needs.
#[derive(Clone)]
struct Hop {
    method: reqwest::Method,
    url: url::Url,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    has_body: bool,
}

impl Client {
    pub fn new() -> Result<Self, HttpError> {
        Self::builder().build()
    }

    pub fn builder() -> ClientBuilder {
        ClientBuilder::default()
    }

    /// The OAuth 2 tokens fetched so far.
    pub fn tokens(&self) -> &TokenStore {
        &self.tokens
    }

    /// The `Cookie` header the jar would send to `url`.
    pub fn cookies_for(&self, url: &str) -> Option<String> {
        use reqwest::cookie::CookieStore as _;
        let url = url::Url::parse(url).ok()?;
        let value = self.jar.as_ref()?.cookies(&url)?;
        value.to_str().ok().map(str::to_string)
    }

    /// The same client, using a collection's certificates and proxy.
    pub fn with_network(&self, network: Network) -> Client {
        let mut client = self.clone();
        client.network = Arc::new(network);
        client
    }

    /// The identity to show at `url`, if the collection names one.
    fn identity_for(&self, url: &url::Url) -> Result<Option<&[u8]>, HttpError> {
        match self.network.certificates.iter().find(|c| c.matches(url)) {
            None => Ok(None),
            Some(certificate) => match &certificate.identity {
                Ok(pem) => Ok(Some(pem)),
                Err(error) => Err(HttpError::Certificate(error.clone())),
            },
        }
    }

    /// A builder set up for a request to `url`.
    fn builder_for(&self, url: &url::Url) -> Result<reqwest::ClientBuilder, HttpError> {
        let mut builder = self.options.http(&self.jar)?;
        if let Some(pem) = self.identity_for(url)? {
            let identity = reqwest::Identity::from_pem(pem)
                .map_err(|e| HttpError::Certificate(e.to_string()))?;
            builder = builder.identity(identity);
        }
        // Switching proxies off for the whole run wins over the collection.
        if self.options.no_proxy {
            return Ok(builder);
        }
        match &self.network.proxy {
            ProxyChoice::Inherit => {}
            ProxyChoice::Off => builder = builder.no_proxy(),
            ProxyChoice::Custom {
                url,
                username,
                password,
                bypass,
            } => {
                let mut proxy = reqwest::Proxy::all(url)?;
                if !username.is_empty() {
                    proxy = proxy.basic_auth(username, password);
                }
                let bypass: Vec<&str> = bypass
                    .split([',', ';', ' '])
                    .map(|host| host.trim_start_matches('*'))
                    .filter(|host| !host.is_empty())
                    .collect();
                let bypass = if bypass.is_empty() {
                    // `*` alone means everything goes directly.
                    None
                } else {
                    reqwest::NoProxy::from_string(&bypass.join(","))
                };
                builder = builder.no_proxy().proxy(proxy.no_proxy(bypass));
            }
        }
        Ok(builder)
    }

    /// How to open a stream to `url` (`http://` or `https://`) with the
    /// settings that HTTP requests to it have.
    pub(crate) fn route(&self, url: &url::Url, alpn: &[&str]) -> Result<Route, HttpError> {
        let secure = url.scheme() == "https";
        let options = &self.options;
        let tls = secure
            .then(|| {
                tunnel::tls_config(
                    options.verify_tls,
                    options.authorities.as_deref(),
                    self.identity_for(url)?,
                    alpn,
                )
                .map_err(HttpError::Certificate)
            })
            .transpose();
        let proxy_tls = tunnel::tls_config(
            options.verify_tls,
            options.authorities.as_deref(),
            None,
            &[],
        )
        .map_err(HttpError::Certificate)?;
        Ok(Route {
            proxy: self.proxy_for(url)?,
            tls: tls?,
            proxy_tls,
            timeout: options.timeout,
        })
    }

    /// The proxy a stream to `url` goes through: the collection's, else the
    /// application's, else the one the environment names.
    fn proxy_for(&self, url: &url::Url) -> Result<Option<Proxy>, HttpError> {
        if self.options.no_proxy {
            return Ok(None);
        }
        let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
        let parse = |address: &str| Proxy::parse(address).map_err(HttpError::Proxy);
        match &self.network.proxy {
            ProxyChoice::Off => Ok(None),
            ProxyChoice::Custom {
                url: address,
                username,
                password,
                bypass,
            } => {
                if tunnel::bypassed(bypass, host) {
                    return Ok(None);
                }
                let mut proxy = parse(address)?;
                if !username.is_empty() {
                    proxy.login = Some((username.clone(), password.clone()));
                }
                Ok(Some(proxy))
            }
            ProxyChoice::Inherit => {
                if let Some(address) = &self.options.proxy {
                    return Ok(Some(parse(address)?));
                }
                let variable = |names: [&str; 2]| {
                    names
                        .iter()
                        .find_map(|name| std::env::var(name).ok())
                        .filter(|value| !value.trim().is_empty())
                };
                let local = host == "localhost"
                    || host
                        .parse::<std::net::IpAddr>()
                        .is_ok_and(|ip| ip.is_loopback());
                let skip = variable(["no_proxy", "NO_PROXY"])
                    .is_some_and(|list| tunnel::bypassed(&list, host));
                if local || skip {
                    return Ok(None);
                }
                let names = if url.scheme() == "https" {
                    ["https_proxy", "HTTPS_PROXY"]
                } else {
                    ["http_proxy", "HTTP_PROXY"]
                };
                variable(names)
                    .or_else(|| variable(["all_proxy", "ALL_PROXY"]))
                    .map(|address| parse(&address))
                    .transpose()
            }
        }
    }

    fn client_for(&self, url: &url::Url) -> Result<reqwest::Client, HttpError> {
        let identity = self.identity_for(url)?;
        if identity.is_none() && self.network.proxy == ProxyChoice::Inherit {
            return Ok(self.inner.clone());
        }
        let key = (identity.map(<[u8]>::to_vec), self.network.proxy.clone());
        let mut special = self.special.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(client) = special.get(&key) {
            return Ok(client.clone());
        }
        let client = self.builder_for(url)?.build()?;
        special.insert(key, client.clone());
        Ok(client)
    }

    pub async fn send(&self, request: &Request) -> Result<Response, HttpError> {
        self.send_watched(request, None).await
    }

    /// Like [`Client::send`], telling `watch` about an event stream while it
    /// is still open. The response comes when the server ends the stream.
    pub async fn send_watched(
        &self,
        request: &Request,
        watch: Option<&StreamListener>,
    ) -> Result<Response, HttpError> {
        let method = reqwest::Method::from_bytes(request.method.as_bytes())
            .map_err(|_| HttpError::Method(request.method.clone()))?;
        let url = url::Url::parse(&request.url).map_err(|_| HttpError::Url(request.url.clone()))?;
        let body = match &request.body {
            Some(Body::Bytes(bytes)) => bytes.clone(),
            Some(Body::Multipart { boundary, parts }) => multipart::encode(boundary, parts).await?,
            Some(Body::File(path)) => multipart::read_file(path).await?,
            None => Vec::new(),
        };
        let mut hop = Hop {
            method,
            url,
            headers: request.headers.clone(),
            body,
            has_body: request.body.is_some(),
        };

        if let Some(Auth::OAuth2(oauth)) = &request.auth {
            let token_url = url::Url::parse(&oauth.access_token_url).ok();
            let http = match &token_url {
                Some(url) => self.client_for(url)?,
                None => self.inner.clone(),
            };
            let token =
                auth::fetch_token(&http, &self.tokens, &self.options.browser, oauth).await?;
            let token = token
                .map(|t| {
                    if oauth.use_id_token {
                        t.id_token
                    } else {
                        t.access_token
                    }
                })
                .filter(|t| !t.is_empty());
            match token {
                Some(token) if oauth.in_url => {
                    let key = if oauth.query_key.is_empty() {
                        "access_token"
                    } else {
                        &oauth.query_key
                    };
                    hop.url.query_pairs_mut().append_pair(key, &token);
                }
                Some(token) => {
                    let value = format!("{} {token}", oauth.header_prefix);
                    hop.headers
                        .retain(|(n, _)| !n.eq_ignore_ascii_case("authorization"));
                    hop.headers
                        .push(("authorization".into(), value.trim().to_string()));
                }
                None => {
                    return Err(HttpError::Auth(
                        "there is no OAuth 2 token and fetching one is switched off".into(),
                    ))
                }
            }
        }

        let options = request.options;
        let origin = hop.url.origin();
        let started = Instant::now();
        let mut redirects = Vec::new();
        loop {
            let same_origin = hop.url.origin() == origin;
            let auth = request
                .auth
                .as_ref()
                .filter(|_| same_origin || options.forward_authorization);
            let (response, sent) = self.exchange(&hop, auth, options.timeout).await?;

            let status = response.status().as_u16();
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| std::str::from_utf8(v.as_bytes()).ok())
                .filter(|_| {
                    options.follow_redirects && matches!(status, 301 | 302 | 303 | 307 | 308)
                })
                .and_then(|location| hop.url.join(location).ok())
                .filter(|url| matches!(url.scheme(), "http" | "https"));
            let Some(location) = location else {
                return finish(response, sent, redirects, started, watch).await;
            };
            if redirects.len() as u32 >= options.max_redirects {
                return Err(HttpError::Redirects(options.max_redirects));
            }
            let to_get = (status == 303 && hop.method != reqwest::Method::HEAD)
                || (matches!(status, 301 | 302) && hop.method == reqwest::Method::POST);
            if to_get {
                hop.method = reqwest::Method::GET;
                hop.body.clear();
                hop.has_body = false;
                hop.headers
                    .retain(|(n, _)| !n.to_ascii_lowercase().starts_with("content-"));
            }
            hop.headers.retain(|(n, _)| !n.eq_ignore_ascii_case("host"));
            if location.origin() != origin && !options.forward_authorization {
                hop.headers.retain(|(n, _)| {
                    !["authorization", "cookie", "proxy-authorization"]
                        .iter()
                        .any(|secret| n.eq_ignore_ascii_case(secret))
                });
            }
            redirects.push(location.to_string());
            hop.url = location;
        }
    }

    /// One request and its response, including the extra round trips of
    /// challenge based authentication.
    async fn exchange(
        &self,
        hop: &Hop,
        auth: Option<&Auth>,
        timeout: Option<Duration>,
    ) -> Result<(reqwest::Response, Vec<(String, String)>), HttpError> {
        let mut hop = hop.clone();
        if let Some(auth) = auth {
            let method = hop.method.as_str().to_string();
            let mut outgoing = Outgoing {
                method: &method,
                url: &mut hop.url,
                headers: &mut hop.headers,
                body: &mut hop.body,
            };
            auth::sign(auth, &mut outgoing).map_err(HttpError::Auth)?;
            hop.has_body |= !hop.body.is_empty();
        }
        match auth {
            Some(Auth::Ntlm(ntlm)) => self.ntlm(hop, ntlm, timeout).await,
            Some(Auth::Digest(digest)) => {
                let http = self.client_for(&hop.url)?;
                let first = transmit(&http, &hop, timeout).await?;
                if first.status() != reqwest::StatusCode::UNAUTHORIZED {
                    return Ok((first, hop.headers));
                }
                let uri = match hop.url.query() {
                    Some(query) => format!("{}?{query}", hop.url.path()),
                    None => hop.url.path().to_string(),
                };
                let answer = first
                    .headers()
                    .get_all(reqwest::header::WWW_AUTHENTICATE)
                    .iter()
                    .filter_map(|v| v.to_str().ok())
                    .find_map(|c| digest.answer(c, hop.method.as_str(), &uri));
                let Some(answer) = answer else {
                    return Ok((first, hop.headers));
                };
                hop.headers
                    .retain(|(n, _)| !n.eq_ignore_ascii_case("authorization"));
                hop.headers.push(("authorization".into(), answer));
                let second = transmit(&http, &hop, timeout).await?;
                Ok((second, hop.headers))
            }
            _ => {
                let http = self.client_for(&hop.url)?;
                Ok((transmit(&http, &hop, timeout).await?, hop.headers))
            }
        }
    }

    async fn ntlm(
        &self,
        mut hop: Hop,
        ntlm: &Ntlm,
        timeout: Option<Duration>,
    ) -> Result<(reqwest::Response, Vec<(String, String)>), HttpError> {
        // A client of its own, so that both messages share one connection. The
        // pool gets the first one back a moment after its answer is read, so a
        // second connection is held off: it would lose the sign-in.
        let http = self
            .builder_for(&hop.url)?
            .http1_only()
            .connector_layer(HoldOff::default())
            .build()?;
        let message = |bytes: Vec<u8>| format!("NTLM {}", base64(bytes));
        let mut first = hop.clone();
        first.body.clear();
        first.has_body = false;
        first
            .headers
            .retain(|(n, _)| !n.eq_ignore_ascii_case("authorization"));
        first
            .headers
            .push(("authorization".into(), message(Ntlm::negotiate())));
        let response = transmit(&http, &first, timeout).await?;
        let challenge = response
            .headers()
            .get_all(reqwest::header::WWW_AUTHENTICATE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find_map(|v| unbase64(v.trim().strip_prefix("NTLM ")?));
        hop.headers
            .retain(|(n, _)| !n.eq_ignore_ascii_case("authorization"));
        if let Some(challenge) = challenge {
            // The connection is free again once the body has been read.
            response.bytes().await?;
            let answer = ntlm
                .authenticate(&challenge)
                .ok_or_else(|| HttpError::Auth("the NTLM challenge is not valid".into()))?;
            hop.headers.push(("authorization".into(), message(answer)));
        }
        let response = transmit(&http, &hop, timeout).await?;
        Ok((response, hop.headers))
    }
}

/// How long a connection after the first waits before it is made.
const SECOND_CONNECTION: Duration = Duration::from_millis(500);

/// A connector layer that delays every connection but the first, so that the
/// pooled one is taken when it comes back in time.
#[derive(Clone, Default)]
struct HoldOff {
    made: Arc<AtomicUsize>,
}

impl<S> tower::Layer<S> for HoldOff {
    type Service = HeldOff<S>;

    fn layer(&self, inner: S) -> HeldOff<S> {
        HeldOff {
            inner,
            made: self.made.clone(),
        }
    }
}

#[derive(Clone)]
struct HeldOff<S> {
    inner: S,
    made: Arc<AtomicUsize>,
}

impl<S, R> tower::Service<R> for HeldOff<S>
where
    S: tower::Service<R>,
    S::Future: Send + 'static,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<S::Response, S::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), S::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, request: R) -> Self::Future {
        let connect = self.inner.call(request);
        let wait = self.made.fetch_add(1, Ordering::Relaxed) > 0;
        Box::pin(async move {
            if wait {
                tokio::time::sleep(SECOND_CONNECTION).await;
            }
            connect.await
        })
    }
}

async fn transmit(
    http: &reqwest::Client,
    hop: &Hop,
    timeout: Option<Duration>,
) -> Result<reqwest::Response, HttpError> {
    let mut headers = HeaderMap::new();
    for (name, value) in &hop.headers {
        let invalid = || HttpError::Header(name.clone());
        headers.append(
            HeaderName::from_bytes(name.as_bytes()).map_err(|_| invalid())?,
            HeaderValue::from_str(value).map_err(|_| invalid())?,
        );
    }
    let mut builder = http
        .request(hop.method.clone(), hop.url.clone())
        .headers(headers);
    if hop.has_body {
        builder = builder.body(hop.body.clone());
    }
    if let Some(timeout) = timeout {
        builder = builder.timeout(timeout);
    }
    Ok(builder.send().await?)
}

async fn finish(
    response: reqwest::Response,
    sent_headers: Vec<(String, String)>,
    redirects: Vec<String>,
    started: Instant,
    watch: Option<&StreamListener>,
) -> Result<Response, HttpError> {
    let mut response = response;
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
        .collect::<Vec<_>>();
    let status_text = status.canonical_reason().unwrap_or_default().to_string();
    let events = headers.iter().any(|(name, value)| {
        name == "content-type" && value.trim_start().starts_with("text/event-stream")
    });
    let body = match watch.filter(|_| events) {
        Some(watch) => {
            watch(StreamEvent::Opened {
                status: status.as_u16(),
                status_text: status_text.clone(),
                headers: headers.clone(),
                url: url.clone(),
            });
            let mut body = Vec::new();
            while let Some(chunk) = response.chunk().await? {
                let room = MAX_STREAM_KEPT.saturating_sub(body.len());
                body.extend_from_slice(&chunk[..chunk.len().min(room)]);
                watch(StreamEvent::Data(chunk.to_vec()));
            }
            body
        }
        None => response.bytes().await?.to_vec(),
    };

    Ok(Response {
        status: status.as_u16(),
        status_text,
        headers,
        body,
        elapsed: started.elapsed(),
        url,
        sent_headers,
        redirects,
    })
}
