//! OAuth 2.0: fetching, caching and refreshing access tokens.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sha2::Sha256;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use crate::util::{base64, base64_url, encode, hash, random_bytes, unix_seconds};

/// How long the browser sign-in may take.
const SIGN_IN_LIMIT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Grant {
    #[default]
    ClientCredentials,
    Password,
    AuthorizationCode,
    Implicit,
}

/// Which call an extra parameter belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Authorization,
    Token,
    Refresh,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtraParam {
    pub step: Step,
    /// `headers`, `queryparams` or `body`.
    pub place: String,
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OAuth2 {
    pub grant: Grant,
    pub access_token_url: String,
    pub refresh_token_url: String,
    pub authorization_url: String,
    pub callback_url: String,
    pub client_id: String,
    pub client_secret: String,
    pub username: String,
    pub password: String,
    pub scope: String,
    pub state: String,
    pub pkce: bool,
    /// Client id and secret go in a Basic header instead of the body.
    pub basic_header: bool,
    pub credentials_id: String,
    /// Use `id_token` instead of `access_token`.
    pub use_id_token: bool,
    /// Put the token in the URL under `query_key` instead of a header.
    pub in_url: bool,
    pub header_prefix: String,
    pub query_key: String,
    pub auto_fetch: bool,
    pub auto_refresh: bool,
    pub extra: Vec<ExtraParam>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Token {
    pub access_token: String,
    pub id_token: String,
    pub refresh_token: String,
    /// Unix seconds; `None` if the server gave no lifetime.
    pub expires_at: Option<u64>,
}

impl Token {
    fn expired(&self) -> bool {
        self.expires_at.is_some_and(|at| unix_seconds() + 5 >= at)
    }
}

/// Tokens kept for the life of the application.
#[derive(Debug, Clone, Default)]
pub struct TokenStore(Arc<Mutex<HashMap<String, Token>>>);

impl TokenStore {
    pub fn clear(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    fn get(&self, key: &str) -> Option<Token> {
        let map = self.0.lock().unwrap_or_else(|e| e.into_inner());
        map.get(key).cloned()
    }

    fn put(&self, key: String, token: Token) {
        let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
        map.insert(key, token);
    }
}

#[derive(Debug, thiserror::Error)]
pub enum OAuth2Error {
    #[error("OAuth 2: {0}")]
    Config(String),
    #[error("OAuth 2 token request failed: {0}")]
    Request(String),
}

fn config(message: impl Into<String>) -> OAuth2Error {
    OAuth2Error::Config(message.into())
}

impl OAuth2 {
    fn key(&self) -> String {
        [
            &self.access_token_url,
            &self.authorization_url,
            &self.client_id,
            &self.username,
            &self.scope,
            &self.credentials_id,
        ]
        .map(String::as_str)
        .join("\n")
    }
}

/// Opens a page in the user's browser.
pub type Browser = Arc<dyn Fn(&str) + Send + Sync>;

/// The token to send, or `None` when fetching is switched off and none is
/// cached.
pub(crate) async fn fetch_token(
    http: &reqwest::Client,
    store: &TokenStore,
    browser: &Browser,
    oauth: &OAuth2,
) -> Result<Option<Token>, OAuth2Error> {
    let key = oauth.key();
    let cached = store.get(&key);
    if let Some(token) = &cached {
        if !token.expired() {
            return Ok(cached);
        }
        if oauth.auto_refresh && !token.refresh_token.is_empty() {
            if let Ok(mut fresh) = refresh(http, oauth, &token.refresh_token).await {
                if fresh.refresh_token.is_empty() {
                    fresh.refresh_token = token.refresh_token.clone();
                }
                store.put(key, fresh.clone());
                return Ok(Some(fresh));
            }
        }
    }
    if !oauth.auto_fetch {
        return Ok(cached);
    }
    let token = match oauth.grant {
        Grant::ClientCredentials => {
            let mut form = vec![("grant_type", "client_credentials".to_string())];
            if !oauth.scope.is_empty() {
                form.push(("scope", oauth.scope.clone()));
            }
            token_call(http, oauth, &oauth.access_token_url, form, Step::Token).await?
        }
        Grant::Password => {
            let mut form = vec![
                ("grant_type", "password".to_string()),
                ("username", oauth.username.clone()),
                ("password", oauth.password.clone()),
            ];
            if !oauth.scope.is_empty() {
                form.push(("scope", oauth.scope.clone()));
            }
            token_call(http, oauth, &oauth.access_token_url, form, Step::Token).await?
        }
        Grant::AuthorizationCode | Grant::Implicit => sign_in(http, browser, oauth).await?,
    };
    store.put(key, token.clone());
    Ok(Some(token))
}

async fn refresh(
    http: &reqwest::Client,
    oauth: &OAuth2,
    refresh_token: &str,
) -> Result<Token, OAuth2Error> {
    let url = if oauth.refresh_token_url.is_empty() {
        &oauth.access_token_url
    } else {
        &oauth.refresh_token_url
    };
    let form = vec![
        ("grant_type", "refresh_token".to_string()),
        ("refresh_token", refresh_token.to_string()),
    ];
    token_call(http, oauth, url, form, Step::Refresh).await
}

async fn token_call(
    http: &reqwest::Client,
    oauth: &OAuth2,
    url: &str,
    form: Vec<(&str, String)>,
    step: Step,
) -> Result<Token, OAuth2Error> {
    if url.trim().is_empty() {
        return Err(config("the access token URL is empty"));
    }
    let mut url = url::Url::parse(url).map_err(|e| config(format!("token URL: {e}")))?;
    let mut body: Vec<(String, String)> =
        form.into_iter().map(|(n, v)| (n.to_string(), v)).collect();
    let mut headers = vec![("accept".to_string(), "application/json".to_string())];
    if oauth.basic_header {
        let pair = format!(
            "{}:{}",
            encode(&oauth.client_id),
            encode(&oauth.client_secret)
        );
        headers.push(("authorization".into(), format!("Basic {}", base64(pair))));
    } else {
        body.push(("client_id".into(), oauth.client_id.clone()));
        if !oauth.client_secret.is_empty() {
            body.push(("client_secret".into(), oauth.client_secret.clone()));
        }
    }
    for extra in oauth.extra.iter().filter(|e| e.step == step) {
        let pair = (extra.name.clone(), extra.value.clone());
        match extra.place.as_str() {
            "headers" => headers.push(pair),
            "queryparams" => {
                url.query_pairs_mut().append_pair(&pair.0, &pair.1);
            }
            _ => body.push(pair),
        }
    }
    let encoded = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(&body)
        .finish();
    let mut request = http
        .post(url)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(encoded)
        .timeout(Duration::from_secs(60));
    for (name, value) in headers {
        request = request.header(name, value);
    }
    let fail = |e: reqwest::Error| OAuth2Error::Request(e.without_url().to_string());
    let response = request.send().await.map_err(fail)?;
    let status = response.status();
    let text = response.text().await.map_err(fail)?;
    parse_token(&text).ok_or_else(|| {
        let shown: String = text.chars().take(300).collect();
        OAuth2Error::Request(format!("{status}: {shown}"))
    })
}

fn parse_token(text: &str) -> Option<Token> {
    let json: serde_json::Value = serde_json::from_str(text).ok().or_else(|| {
        // Some servers answer with a form.
        let pairs: serde_json::Map<String, serde_json::Value> =
            url::form_urlencoded::parse(text.as_bytes())
                .map(|(n, v)| (n.into_owned(), v.into_owned().into()))
                .collect();
        Some(pairs.into())
    })?;
    let string = |key: &str| {
        json.get(key)
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string()
    };
    let lifetime = json
        .get("expires_in")
        .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()));
    let token = Token {
        access_token: string("access_token"),
        id_token: string("id_token"),
        refresh_token: string("refresh_token"),
        expires_at: lifetime.map(|s| unix_seconds().saturating_add(s)),
    };
    (!token.access_token.is_empty() || !token.id_token.is_empty()).then_some(token)
}

/// The authorization code and implicit grants: the user signs in with their
/// browser, and the server sends them back to a listener on this computer.
async fn sign_in(
    http: &reqwest::Client,
    browser: &Browser,
    oauth: &OAuth2,
) -> Result<Token, OAuth2Error> {
    let callback =
        url::Url::parse(&oauth.callback_url).map_err(|e| config(format!("callback URL: {e}")))?;
    let host = callback.host_str().unwrap_or_default();
    if callback.scheme() != "http" || !matches!(host, "localhost" | "127.0.0.1" | "[::1]") {
        return Err(config(
            "Brusso can only receive the sign-in on this computer; set the callback URL to \
             something like http://localhost:8765/callback and register it with the server",
        ));
    }
    let port = callback.port_or_known_default().unwrap_or(80);
    let address = match host {
        "[::1]" => "::1",
        _ => "127.0.0.1",
    };
    let listener = TcpListener::bind((address, port))
        .await
        .map_err(|e| config(format!("cannot listen on port {port}: {e}")))?;

    let implicit = oauth.grant == Grant::Implicit;
    let state = if oauth.state.is_empty() {
        base64_url(random_bytes::<16>())
    } else {
        oauth.state.clone()
    };
    let verifier = base64_url(random_bytes::<32>());
    let mut url = url::Url::parse(&oauth.authorization_url)
        .map_err(|e| config(format!("authorization URL: {e}")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(config("the authorization URL must be http or https"));
    }
    {
        let mut query = url.query_pairs_mut();
        query
            .append_pair("response_type", if implicit { "token" } else { "code" })
            .append_pair("client_id", &oauth.client_id)
            .append_pair("redirect_uri", &oauth.callback_url)
            .append_pair("state", &state);
        if !oauth.scope.is_empty() {
            query.append_pair("scope", &oauth.scope);
        }
        if oauth.pkce && !implicit {
            query
                .append_pair("code_challenge", &base64_url(hash::<Sha256>(&verifier)))
                .append_pair("code_challenge_method", "S256");
        }
        for extra in &oauth.extra {
            if extra.step == Step::Authorization && extra.place == "queryparams" {
                query.append_pair(&extra.name, &extra.value);
            }
        }
    }
    browser(url.as_str());

    let answer = tokio::time::timeout(SIGN_IN_LIMIT, receive(&listener, callback.path(), implicit))
        .await
        .map_err(|_| config("timed out waiting for the browser sign-in"))??;
    let get = |key: &str| {
        answer
            .iter()
            .find(|(n, _)| n == key)
            .map(|(_, v)| v.clone())
    };
    if let Some(error) = get("error") {
        return Err(OAuth2Error::Request(error));
    }
    if get("state").as_deref() != Some(&state) {
        return Err(config("the sign-in answer has the wrong `state`"));
    }
    if implicit {
        let form = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(&answer)
            .finish();
        return parse_token(&form).ok_or_else(|| config("the answer has no token"));
    }
    let code = get("code").ok_or_else(|| config("the answer has no code"))?;
    let mut form = vec![
        ("grant_type", "authorization_code".to_string()),
        ("code", code),
        ("redirect_uri", oauth.callback_url.clone()),
    ];
    if oauth.pkce {
        form.push(("code_verifier", verifier));
    }
    token_call(http, oauth, &oauth.access_token_url, form, Step::Token).await
}

/// Waits for the browser to come back to `path` and returns what it brought.
async fn receive(
    listener: &TcpListener,
    path: &str,
    implicit: bool,
) -> Result<Vec<(String, String)>, OAuth2Error> {
    // The implicit grant answers in the fragment, which browsers keep to
    // themselves, so a small page sends it on.
    const FORWARD: &str = "<script>location.replace('?brusso=1&'+location.hash.slice(1))</script>";
    const DONE: &str = "<p>Signed in. You can close this tab and go back to Brusso.</p>";
    loop {
        let (mut stream, _) = listener.accept().await.map_err(|e| config(e.to_string()))?;
        let mut head = Vec::new();
        let mut chunk = [0u8; 2048];
        let read = async {
            while !head.windows(4).any(|w| w == b"\r\n\r\n") && head.len() < 64 * 1024 {
                match stream.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => head.extend_from_slice(&chunk[..n]),
                }
            }
        };
        if tokio::time::timeout(Duration::from_secs(5), read)
            .await
            .is_err()
        {
            continue;
        }
        let head = String::from_utf8_lossy(&head);
        let target = head.split_whitespace().nth(1).unwrap_or_default();
        let (at, query) = target.split_once('?').unwrap_or((target, ""));
        let pairs: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect();
        let (status, page, done) = if at != path {
            ("404 Not Found", "", false)
        } else if implicit && !pairs.iter().any(|(n, _)| n == "brusso") {
            ("200 OK", FORWARD, false)
        } else {
            ("200 OK", DONE, true)
        };
        let response = format!(
            "HTTP/1.1 {status}\r\ncontent-type: text/html; charset=utf-8\r\n\
             content-length: {}\r\nconnection: close\r\n\r\n{page}",
            page.len()
        );
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.shutdown().await;
        if done {
            return Ok(pairs);
        }
    }
}
