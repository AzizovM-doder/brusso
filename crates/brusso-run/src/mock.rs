//! A mock server that answers with the response examples of a collection.
//!
//! A request is matched on its method and path, where `:name` and `{{name}}`
//! segments stand for anything. Among several examples of one path, the
//! `x-mock-response-name` or `x-mock-response-code` header picks one; else the
//! one with the most matching query parameters, then a successful one.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;

use crate::collection::Collection;
use crate::examples::{self, Example};
use crate::requests_in;
use crate::serve::{self, Incoming, Reply, Server};

/// As many log entries as are kept.
const MAX_LOG: usize = 500;

/// Picks an example by its name.
pub const NAME_HEADER: &str = "x-mock-response-name";
/// Picks an example by its status.
pub const CODE_HEADER: &str = "x-mock-response-code";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub method: String,
    /// `/users/:id`.
    pub path: String,
    /// What the example's URL has after `?`.
    pub query: Vec<(String, String)>,
    /// The request the example belongs to.
    pub request: String,
    pub file: PathBuf,
    pub example: Example,
}

/// The path of a request URL as written, such as `{{baseUrl}}/users/:id?x=1`.
pub fn path_of(url: &str) -> (String, Vec<(String, String)>) {
    let url = url.split('#').next().unwrap_or_default().trim();
    let (url, query) = url.split_once('?').unwrap_or((url, ""));
    let rest = if let Some((_, after)) = url.split_once("://") {
        after.find('/').map_or("", |at| &after[at..])
    } else if url.starts_with("{{") {
        // `{{baseUrl}}/users`: the variable stands for the server.
        url.find("}}").map_or("", |at| &url[at + 2..])
    } else if url.starts_with('/') {
        url
    } else {
        // `localhost:3000/users` or `api.example.com/users`.
        let host = url.split('/').next().unwrap_or_default();
        if host.contains(['.', ':']) || host == "localhost" {
            &url[host.len()..]
        } else {
            url
        }
    };
    let path = format!("/{}", rest.trim_matches('/'));
    let query = query
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(name), decode(value))
        })
        .collect();
    (path, query)
}

fn decode(text: &str) -> String {
    percent_encoding::percent_decode_str(text)
        .decode_utf8_lossy()
        .into_owned()
}

/// Every example of the HTTP requests in `collection`, and what could not be
/// read.
pub fn routes(collection: &Collection) -> (Vec<Route>, Vec<String>) {
    let mut routes = Vec::new();
    let mut problems = Vec::new();
    for item in requests_in(&collection.items, None) {
        let found = match examples::list(&item.path) {
            Ok(found) => found,
            Err(error) => {
                problems.push(format!("{}: {error}", item.name));
                continue;
            }
        };
        for example in found {
            let (path, query) = path_of(&example.url);
            routes.push(Route {
                method: example.method.to_ascii_uppercase(),
                path,
                query,
                request: item.name.clone(),
                file: item.path.clone(),
                example,
            });
        }
    }
    (routes, problems)
}

fn segments(path: &str) -> impl Iterator<Item = &str> {
    path.split('/').filter(|s| !s.is_empty())
}

/// How many segments of `pattern` are literal, if it matches `path`.
fn fits(pattern: &str, path: &str) -> Option<usize> {
    let mut wanted = segments(pattern);
    let mut given = segments(path);
    let mut literal = 0;
    loop {
        match (wanted.next(), given.next()) {
            (None, None) => return Some(literal),
            (Some(wanted), Some(given)) => {
                if wanted.starts_with(':') || wanted.contains("{{") {
                    continue;
                }
                if decode(wanted) != decode(given) {
                    return None;
                }
                literal += 1;
            }
            _ => return None,
        }
    }
}

/// The route that answers `incoming`.
pub fn select<'a>(routes: &'a [Route], incoming: &Incoming) -> Option<&'a Route> {
    let mut method = incoming.method.to_ascii_uppercase();
    // HEAD is answered as GET, without the body.
    if method == "HEAD" && !routes.iter().any(|r| r.method == "HEAD") {
        method = "GET".to_string();
    }
    let (_, query) = path_of(&format!("/?{}", incoming.query));
    let name = incoming.header(NAME_HEADER);
    let code = incoming.header(CODE_HEADER);
    routes
        .iter()
        .enumerate()
        .filter(|(_, route)| route.method == method)
        .filter(|(_, route)| name.is_none_or(|n| route.example.name.eq_ignore_ascii_case(n)))
        .filter(|(_, route)| code.is_none_or(|c| route.example.status.to_string() == c.trim()))
        .filter_map(|(at, route)| {
            let literal = fits(&route.path, &incoming.path)?;
            let matched = route
                .query
                .iter()
                .filter(|(name, value)| {
                    query
                        .iter()
                        .any(|(n, v)| n == name && (v == value || value.contains("{{")))
                })
                .count();
            let missed = route.query.len() - matched;
            let ok = (200..300).contains(&route.example.status);
            let rank = (
                literal,
                matched,
                ok,
                std::cmp::Reverse(missed),
                std::cmp::Reverse(at),
            );
            Some((rank, route))
        })
        .max_by_key(|(rank, _)| *rank)
        .map(|(_, route)| route)
}

/// Headers that describe how the recorded response travelled, not this one.
const TRANSPORT_HEADERS: [&str; 6] = [
    "content-length",
    "content-encoding",
    "transfer-encoding",
    "connection",
    "keep-alive",
    "set-cookie",
];

fn reply_of(example: &Example) -> Reply {
    let mut headers: Vec<(String, String)> = example
        .headers
        .iter()
        .filter(|(name, _)| {
            !TRANSPORT_HEADERS
                .iter()
                .any(|h| name.eq_ignore_ascii_case(h))
        })
        .cloned()
        .collect();
    let has = |headers: &[(String, String)], name: &str| {
        headers.iter().any(|(n, _)| n.eq_ignore_ascii_case(name))
    };
    if !has(&headers, "content-type") {
        let kind = match example.body_type.as_str() {
            "json" => "application/json",
            "xml" => "application/xml",
            "html" => "text/html; charset=utf-8",
            "binary" => "application/octet-stream",
            _ => "text/plain; charset=utf-8",
        };
        headers.push(("content-type".into(), kind.into()));
    }
    let body = match example.body_type.as_str() {
        "binary" | "base64" => base64::engine::general_purpose::STANDARD
            .decode(example.body.trim())
            .unwrap_or_else(|_| example.body.clone().into_bytes()),
        _ => example.body.clone().into_bytes(),
    };
    Reply {
        status: if example.status == 0 {
            200
        } else {
            example.status
        },
        headers,
        body,
    }
}

/// One request the mock server got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Seconds since 1970.
    pub time: u64,
    pub method: String,
    pub path: String,
    pub status: u16,
    /// `request / example`, if one answered.
    pub route: Option<String>,
}

/// Told about every request a mock server gets.
pub type OnRequest = Box<dyn Fn(&Entry) + Send + Sync>;

type Listener = Arc<dyn Fn(&Entry) + Send + Sync>;

#[derive(Default)]
struct Shared {
    routes: Mutex<Vec<Route>>,
    log: Mutex<VecDeque<Entry>>,
    delay: Mutex<Duration>,
    listener: Option<Listener>,
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|e| e.into_inner())
}

/// A running mock server. Dropping it stops it.
pub struct Mock {
    server: Server,
    shared: Arc<Shared>,
}

impl Mock {
    /// Listens on `127.0.0.1:port`; 0 picks a free port. `listener` is told
    /// about every request.
    pub async fn start(
        port: u16,
        routes: Vec<Route>,
        delay: Duration,
        listener: Option<OnRequest>,
    ) -> Result<Mock, String> {
        let shared = Arc::new(Shared {
            routes: Mutex::new(routes),
            log: Mutex::default(),
            delay: Mutex::new(delay),
            listener: listener.map(Arc::from),
        });
        let handled = shared.clone();
        let server = serve::start(port, move |incoming| handle(handled.clone(), incoming)).await?;
        Ok(Mock { server, shared })
    }

    pub fn port(&self) -> u16 {
        self.server.port
    }

    pub fn url(&self) -> String {
        self.server.url()
    }

    pub fn routes(&self) -> Vec<Route> {
        lock(&self.shared.routes).clone()
    }

    /// Replaces what the server answers with, as after an example changed.
    pub fn set_routes(&self, routes: Vec<Route>) {
        *lock(&self.shared.routes) = routes;
    }

    pub fn set_delay(&self, delay: Duration) {
        *lock(&self.shared.delay) = delay;
    }

    /// The requests received, newest first.
    pub fn log(&self) -> Vec<Entry> {
        lock(&self.shared.log).iter().cloned().collect()
    }
}

async fn handle(shared: Arc<Shared>, incoming: Incoming) -> Reply {
    let delay = *lock(&shared.delay);
    let (mut reply, answered) = {
        let routes = lock(&shared.routes);
        match select(&routes, &incoming) {
            Some(route) => (
                reply_of(&route.example),
                Some(format!("{} / {}", route.request, route.example.name)),
            ),
            // A browser asks this before a request from another origin.
            None if incoming.method == "OPTIONS"
                && incoming.header("access-control-request-method").is_some() =>
            {
                (
                    Reply {
                        status: 204,
                        ..Reply::default()
                    },
                    Some("CORS preflight".to_string()),
                )
            }
            None => (not_found(&routes, &incoming), None),
        }
    };
    // Any page may call a mock, as with Bruno's.
    if !reply
        .headers
        .iter()
        .any(|(n, _)| n.eq_ignore_ascii_case("access-control-allow-origin"))
    {
        reply
            .headers
            .push(("access-control-allow-origin".into(), "*".into()));
    }
    if incoming.method == "OPTIONS" {
        for (name, asked) in [
            (
                "access-control-allow-methods",
                "access-control-request-method",
            ),
            (
                "access-control-allow-headers",
                "access-control-request-headers",
            ),
        ] {
            if let Some(value) = incoming.header(asked) {
                reply.headers.push((name.into(), value.into()));
            }
        }
    }
    let entry = Entry {
        time: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
        method: incoming.method,
        path: if incoming.query.is_empty() {
            incoming.path
        } else {
            format!("{}?{}", incoming.path, incoming.query)
        },
        status: reply.status,
        route: answered,
    };
    {
        let mut log = lock(&shared.log);
        log.push_front(entry.clone());
        log.truncate(MAX_LOG);
    }
    if let Some(listener) = &shared.listener {
        listener(&entry);
    }
    if !delay.is_zero() {
        tokio::time::sleep(delay).await;
    }
    reply
}

fn not_found(routes: &[Route], incoming: &Incoming) -> Reply {
    let mut known: Vec<String> = routes
        .iter()
        .map(|r| format!("{} {}", r.method, r.path))
        .collect();
    known.dedup();
    let body = serde_json::json!({
        "error": format!("No mock response for {} {}", incoming.method, incoming.path),
        "routes": known,
    });
    Reply::new(
        404,
        "application/json",
        serde_json::to_vec_pretty(&body).unwrap_or_default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(method: &str, url: &str, name: &str, status: u16) -> Route {
        let (path, query) = path_of(url);
        Route {
            method: method.to_string(),
            path,
            query,
            request: "r".into(),
            file: PathBuf::new(),
            example: Example {
                name: name.into(),
                status,
                ..Example::default()
            },
        }
    }

    fn get(path: &str, query: &str, headers: &[(&str, &str)]) -> Incoming {
        Incoming {
            method: "GET".into(),
            path: path.into(),
            query: query.into(),
            headers: headers
                .iter()
                .map(|(n, v)| (n.to_string(), v.to_string()))
                .collect(),
            body: Vec::new(),
        }
    }

    #[test]
    fn paths_of_written_urls() {
        for (url, path) in [
            ("{{baseUrl}}/users/:id", "/users/:id"),
            ("https://api.example.com/v1/users/", "/v1/users"),
            ("localhost:3000/a", "/a"),
            ("api.example.com/a/b", "/a/b"),
            ("/a?x=1", "/a"),
            ("{{baseUrl}}", "/"),
            ("https://example.com", "/"),
            ("users/list", "/users/list"),
        ] {
            assert_eq!(path_of(url).0, path, "{url}");
        }
        assert_eq!(
            path_of("{{u}}/a?status=a%20b&flag").1,
            [("status".into(), "a b".into()), ("flag".into(), "".into())]
        );
    }

    #[test]
    fn choosing_among_examples() {
        let routes = [
            route("GET", "{{u}}/users/:id", "missing", 404),
            route("GET", "{{u}}/users/:id", "found", 200),
            route("GET", "{{u}}/users/me", "me", 200),
            route("GET", "{{u}}/users/:id?full=true", "full", 200),
            route("POST", "{{u}}/users", "created", 201),
        ];
        let name = |incoming: Incoming| select(&routes, &incoming).map(|r| r.example.name.clone());
        // A successful one before an error, whatever the file order.
        assert_eq!(name(get("/users/7", "", &[])).as_deref(), Some("found"));
        // A literal segment before a parameter.
        assert_eq!(name(get("/users/me", "", &[])).as_deref(), Some("me"));
        assert_eq!(
            name(get("/users/7", "full=true", &[])).as_deref(),
            Some("full")
        );
        assert_eq!(
            name(get("/users/7", "", &[(CODE_HEADER, "404")])).as_deref(),
            Some("missing")
        );
        assert_eq!(
            name(get("/users/7", "", &[(NAME_HEADER, "Full")])).as_deref(),
            Some("full")
        );
        // An error example never wins only because it asks for no query.
        let two = [
            route("GET", "{{u}}/a?_limit=3", "ok", 200),
            route("GET", "{{u}}/a", "broken", 500),
        ];
        let of = |q: &str| select(&two, &get("/a", q, &[])).map(|r| r.example.name.as_str());
        assert_eq!(of(""), Some("ok"));
        assert_eq!(of("_limit=3"), Some("ok"));
        assert_eq!(name(get("/users", "", &[])), None);
        assert_eq!(name(get("/users/7/posts", "", &[])), None);
        let mut head = get("/users/7", "", &[]);
        head.method = "HEAD".into();
        assert_eq!(name(head).as_deref(), Some("found"));
    }

    #[tokio::test]
    async fn answers_over_http() {
        let mut found = route("GET", "{{u}}/users/:id", "found", 200);
        found.example.body_type = "json".into();
        found.example.body = "{\"id\":1}".into();
        found.example.headers = vec![
            ("content-length".into(), "999".into()),
            ("content-encoding".into(), "gzip".into()),
            ("x-from".into(), "example".into()),
        ];
        let mock = Mock::start(0, vec![found], Duration::ZERO, None)
            .await
            .unwrap();
        let client = brusso_http::Client::builder().build().unwrap();
        let send = |method: &str, path: &str| brusso_http::Request {
            method: method.into(),
            url: format!("{}{path}", mock.url()),
            ..brusso_http::Request::default()
        };
        let reply = client.send(&send("GET", "/users/5")).await.unwrap();
        assert_eq!(reply.status, 200);
        assert_eq!(reply.text(), "{\"id\":1}");
        assert_eq!(reply.header("content-type"), Some("application/json"));
        assert_eq!(reply.header("x-from"), Some("example"));
        assert_eq!(reply.header("access-control-allow-origin"), Some("*"));

        let reply = client.send(&send("GET", "/nothing")).await.unwrap();
        assert_eq!(reply.status, 404);
        assert!(reply.text().contains("GET /users/:id"), "{}", reply.text());

        let mut preflight = send("OPTIONS", "/users/5");
        preflight.headers = vec![("access-control-request-method".into(), "PUT".into())];
        let reply = client.send(&preflight).await.unwrap();
        assert_eq!(reply.status, 204);
        assert_eq!(reply.header("access-control-allow-methods"), Some("PUT"));

        let log = mock.log();
        assert_eq!(log.len(), 3);
        assert_eq!(log[2].route.as_deref(), Some("r / found"));
        assert_eq!(log[1].status, 404);

        mock.set_routes(Vec::new());
        let reply = client.send(&send("GET", "/users/5")).await.unwrap();
        assert_eq!(reply.status, 404);

        // Dropping the server frees the port.
        let port = mock.port();
        drop(mock);
        tokio::time::sleep(Duration::from_millis(100)).await;
        let again = Mock::start(port, Vec::new(), Duration::ZERO, None).await;
        assert!(again.is_ok());
    }
}
