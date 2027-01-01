//! Bruno Apps: a page of the user's own over one request, or over the whole
//! collection. Bruno shows it inside itself; Brusso serves it on this computer
//! and it opens in the browser, with the same `bru.ctx`.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use rand::Rng as _;
use serde_json::{json, Map, Value};

use crate::collection::{self, read_document, Collection, Item};
use crate::format::Format;
use crate::serve::{self, Incoming, Reply, Server};
use crate::{draft, save, Context, Outcome};

const BRIDGE: &str = include_str!("../assets/app-bridge.js");
const API: &str = "/__brusso/api";
const TOKEN_HEADER: &str = "x-brusso-token";
const MAX_LOG: usize = 50;

/// What a new App starts with.
pub const TEMPLATE_COLLECTION: &str = "<!doctype html>
<h1>Requests</h1>
<ul id=\"requests\"></ul>
<pre id=\"out\"></pre>
<script>
  bru.ctx.onInit = async () => {
    for (const request of await bru.ctx.listRequests()) {
      const button = document.createElement('button');
      button.textContent = `${request.method || request.type} ${request.name}`;
      button.onclick = async () => {
        const response = await bru.ctx.runRequest(request.pathname);
        document.getElementById('out').textContent = JSON.stringify(response, null, 2);
      };
      const line = document.createElement('li');
      line.append(button);
      document.getElementById('requests').append(line);
    }
  };
</script>
";

pub const TEMPLATE_REQUEST: &str = "<!doctype html>
<button id=\"send\">Send</button>
<pre id=\"out\"></pre>
<script>
  document.getElementById('send').onclick = async () => {
    const response = await bru.ctx.submitRequest();
    document.getElementById('out').textContent = JSON.stringify(response, null, 2);
  };
</script>
";

/// The App in one file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Source {
    pub name: String,
    pub code: String,
    /// Bruno shows it in place of the response.
    pub enabled: bool,
    /// An App of its own, not attached to a request.
    pub standalone: bool,
}

pub fn read(path: &Path) -> Result<Source, String> {
    let doc = read_document(path)?;
    let standalone = doc.get("meta", "type") == Some("app");
    Ok(Source {
        name: doc.name().unwrap_or_default().to_string(),
        code: doc.get("app", "code").unwrap_or_default().to_string(),
        enabled: doc.get("app", "enabled") == Some("true"),
        standalone,
    })
}

/// Writes the App into its file, leaving everything else as it is.
pub fn write(path: &Path, code: &str, enabled: bool) -> Result<(), String> {
    let (source, mut doc) = collection::read_source(path)?;
    let standalone = doc.get("meta", "type") == Some("app");
    let code = code.replace("\r\n", "\n");
    let code = code.trim_end_matches('\n');
    draft::set_app(&mut doc, code, enabled && !standalone && !code.is_empty());
    let text = match Format::of_file(path) {
        Format::Bru => {
            let mut text = doc.to_bru().map_err(|e| e.to_string())?;
            if source.contains("\r\n") && !text.contains("\r\n") {
                text = text.replace('\n', "\r\n");
            }
            // Never write a file that would read back as something else.
            let read = brusso_bru::parse(&text).map_err(|e| e.to_string())?;
            if read.get("app", "code").unwrap_or_default() != code {
                return Err("this code cannot be written into a .bru file".to_string());
            }
            text
        }
        Format::Yml => crate::yml::write(&doc, &source)?,
    };
    save::replace(path, &source, &text).map_err(|e| e.to_string())
}

/// `code` with `window.bru` set up before anything of its own runs.
fn page(code: &str, token: &str, state: &Value) -> String {
    // `<` must not end the script element early.
    let quoted = |value: &Value| value.to_string().replace('<', "\\u003c");
    let script = format!(
        "<script>{}</script>",
        BRIDGE
            .replace("__BRUSSO_TOKEN__", &quoted(&Value::from(token)))
            .replace("__BRUSSO_STATE__", &quoted(state))
    );
    let lower = code.to_ascii_lowercase();
    let after = |start: usize| lower[start..].find('>').map(|end| start + end + 1);
    let head = lower
        .match_indices("<head")
        .find(|(at, _)| {
            lower[at + 5..]
                .chars()
                .next()
                .is_some_and(|c| c == '>' || c.is_ascii_whitespace())
        })
        .and_then(|(at, _)| after(at));
    let doctype = lower
        .trim_start()
        .starts_with("<!doctype")
        .then(|| after(lower.find("<!doctype").unwrap_or(0)))
        .flatten();
    match head.or(doctype) {
        Some(at) => format!("{}{script}{}", &code[..at], &code[at..]),
        None => format!("<!doctype html><meta charset=\"utf-8\">{script}{code}"),
    }
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(|e| e.into_inner())
}

struct Shared {
    file: PathBuf,
    root: PathBuf,
    context: Mutex<Context>,
    token: String,
    port: Mutex<u16>,
    log: Mutex<VecDeque<String>>,
}

/// A served App. Dropping it stops the server.
pub struct App {
    server: Server,
    shared: Arc<Shared>,
}

impl App {
    /// Serves the App of `file` on a free port of this computer.
    pub async fn start(file: PathBuf, context: Context) -> Result<App, String> {
        let root = context.root.clone().ok_or("no collection is open")?;
        let file = file.canonicalize().map_err(|e| e.to_string())?;
        let token: String = rand::thread_rng()
            .gen::<[u8; 24]>()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let shared = Arc::new(Shared {
            file,
            root,
            context: Mutex::new(context),
            token,
            port: Mutex::new(0),
            log: Mutex::default(),
        });
        let handled = shared.clone();
        let server = serve::start(0, move |incoming| handle(handled.clone(), incoming)).await?;
        *lock(&shared.port) = server.port;
        Ok(App { server, shared })
    }

    /// The address to open; it holds the key to the App.
    pub fn url(&self) -> String {
        format!("{}/?token={}", self.server.url(), self.shared.token)
    }

    /// Follows a change of environment or settings.
    pub fn set_context(&self, context: Context) {
        *lock(&self.shared.context) = context;
    }

    /// What the App logged with `bru.ctx.log`, oldest first.
    pub fn log(&self) -> Vec<String> {
        lock(&self.shared.log).iter().cloned().collect()
    }
}

async fn handle(shared: Arc<Shared>, incoming: Incoming) -> Reply {
    // A web site that points its own name at this computer gets nothing.
    let port = *lock(&shared.port);
    let host = incoming.header("host").unwrap_or_default();
    if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") {
        return refuse(403, "Wrong host.");
    }
    match (incoming.method.as_str(), incoming.path.as_str()) {
        ("GET", "/") if incoming.query == format!("token={}", shared.token) => {
            match open(&shared) {
                Ok(html) => {
                    let mut reply = Reply::new(200, "text/html; charset=utf-8", html);
                    // Scripts the App loads from elsewhere must not learn the key.
                    reply
                        .headers
                        .push(("referrer-policy".into(), "no-referrer".into()));
                    reply
                        .headers
                        .push(("cache-control".into(), "no-store".into()));
                    reply
                }
                Err(error) => refuse(500, &error),
            }
        }
        ("POST", API) if incoming.header(TOKEN_HEADER) == Some(shared.token.as_str()) => {
            let answer = match serde_json::from_slice::<Value>(&incoming.body) {
                Ok(asked) => call(&shared, &asked).await,
                Err(error) => Err(error.to_string()),
            };
            let (status, body) = match answer {
                Ok(result) => (200, json!({ "result": result })),
                Err(error) => (400, json!({ "error": error })),
            };
            Reply::new(status, "application/json", body.to_string())
        }
        _ => refuse(403, "Open the App from Brusso."),
    }
}

fn refuse(status: u16, why: &str) -> Reply {
    Reply::new(status, "text/plain; charset=utf-8", why)
}

/// The variables the App may see: secret values stay in Brusso.
fn variables(shared: &Shared, context: &Context) -> Result<Value, String> {
    let doc = read_document(&shared.file)?;
    let map: Map<String, Value> = context
        .variable_list(&shared.file, &doc)
        .into_iter()
        .filter(|v| !v.secret)
        .map(|v| (v.name, Value::String(v.value)))
        .collect();
    Ok(map.into())
}

fn open(shared: &Shared) -> Result<String, String> {
    let source = read(&shared.file)?;
    if source.code.trim().is_empty() {
        return Err("This App has no code yet.".to_string());
    }
    let context = lock(&shared.context).clone();
    let state = json!({
        "level": if source.standalone { "collection" } else { "request" },
        "variables": variables(shared, &context)?,
        "collection": {
            "name": context.collection_name,
            "pathname": shared.root.display().to_string(),
        },
    });
    Ok(page(&source.code, &shared.token, &state))
}

async fn call(shared: &Shared, asked: &Value) -> Result<Value, String> {
    let params = &asked["params"];
    let context = lock(&shared.context).clone();
    match asked["method"].as_str().unwrap_or_default() {
        "log" => {
            let mut log = lock(&shared.log);
            log.push_back(params["text"].as_str().unwrap_or_default().to_string());
            while log.len() > MAX_LOG {
                log.pop_front();
            }
            Ok(Value::Null)
        }
        "setVariable" => {
            let name = params["name"].as_str().filter(|n| !n.is_empty());
            let name = name.ok_or("a variable needs a name")?;
            context.state.set_runtime(name, params["value"].clone());
            Ok(json!({ "variables": variables(shared, &context)? }))
        }
        "listRequests" => {
            let collection = Collection::open(&shared.root).map_err(|e| e.to_string())?;
            let mut found = Vec::new();
            summaries(&collection.items, &mut found);
            Ok(found.into())
        }
        "run" => {
            let standalone = read(&shared.file)?.standalone;
            let file = match params["pathname"].as_str() {
                Some(path) if standalone => Path::new(path)
                    .canonicalize()
                    .ok()
                    .filter(|p| p.starts_with(&shared.root))
                    .ok_or_else(|| format!("no such request in the collection: {path}"))?,
                // An App of a request sends that request only.
                _ if !standalone => shared.file.clone(),
                _ => return Err("runRequest needs the request's pathname".to_string()),
            };
            let document = read_document(&file)?;
            if document.get("meta", "type") == Some("app") {
                return Err("an App cannot be sent".to_string());
            }
            let mut sending = context.clone();
            sending.overrides = params["runtimeVariables"]
                .as_object()
                .into_iter()
                .flatten()
                .map(|(name, value)| (name.clone(), value.clone()))
                .collect();
            let outcome = sending.execute(&file, &document).await;
            let mut result = results(&outcome);
            result["variables"] = variables(shared, &context)?;
            Ok(result)
        }
        other => Err(format!("unknown method {other}")),
    }
}

fn summaries(items: &[Item], found: &mut Vec<Value>) {
    for item in items {
        match item {
            Item::Folder(folder) => summaries(&folder.items, found),
            Item::Request(request) => {
                let Ok(doc) = read_document(&request.path) else {
                    continue;
                };
                let kind = match doc.get("meta", "type") {
                    Some("app") => continue,
                    Some("grpc") => "grpc",
                    Some("ws" | "websocket") => "ws",
                    _ if doc.body_mode() == "graphql" => "graphql",
                    _ => "http",
                };
                found.push(json!({
                    "uid": request.path.display().to_string(),
                    "name": request.name,
                    "pathname": request.path.display().to_string(),
                    "type": kind,
                    "method": request.method.clone().unwrap_or_default(),
                    "url": doc.url().unwrap_or_default(),
                }));
            }
        }
    }
}

/// An outcome in the shapes of Bruno's App API.
fn results(outcome: &Outcome) -> Value {
    let response = match &outcome.response {
        Some(response) => {
            let headers: Map<String, Value> = response
                .headers
                .iter()
                .map(|(n, v)| (n.clone(), Value::String(v.clone())))
                .collect();
            let text = response.text();
            let data = serde_json::from_str::<Value>(&text)
                .unwrap_or_else(|_| Value::String(text.to_string()));
            json!({
                "status": response.status,
                "statusText": response.status_text,
                "data": data,
                "headers": headers,
                "duration": response.elapsed_ms() as u64,
                "size": response.body.len(),
            })
        }
        None => json!({
            "status": null,
            "statusText": outcome.error.clone().unwrap_or_else(|| "not sent".to_string()),
            "data": null,
            "headers": null,
            "duration": null,
            "size": null,
        }),
    };
    let list = |results: &[crate::TestResult], name: &str| -> Vec<Value> {
        results
            .iter()
            .enumerate()
            .map(|(at, r)| {
                let mut entry = json!({
                    "uid": format!("{name}{at}"),
                    "status": r.status,
                    "error": r.error,
                });
                entry[if name == "a" { "name" } else { "description" }] =
                    Value::String(r.description.clone());
                entry
            })
            .collect()
    };
    json!({
        "response": response,
        "assertions": list(&outcome.assertions, "a"),
        "tests": list(&outcome.tests, "t"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bridge_goes_first() {
        let state = json!({"variables": {"x": "</script><b>"}});
        for code in [
            "<!DOCTYPE html><html><head><script>app()</script></head></html>",
            "<!doctype html>\n<script>app()</script>",
            "<header>x</header><script>app()</script>",
        ] {
            let page = page(code, "abc", &state);
            let bridge = page.find("window.bru = bru").unwrap();
            assert!(bridge < page.find("app()").unwrap(), "{code}");
            assert!(!page.contains("</script><b>"));
            assert!(page.to_ascii_lowercase().starts_with("<!doctype"), "{code}");
        }
    }

    #[test]
    fn reads_and_writes_both_formats() {
        let dir = std::env::temp_dir().join(format!("brusso-apps-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // As Bruno's own writer lays them out.
        let bru = dir.join("r.bru");
        std::fs::write(
            &bru,
            "meta {\n  name: With app\n  type: http\n  seq: 1\n}\n\nget {\n  url: http://x/y\n  \
             body: none\n  auth: none\n}\n\napp {\n  enabled: true\n  code: '''\n    <h1>Hello</h1>\n    \
             <script>\n      bru.ctx.log(\"x\");\n    </script>\n  '''\n}\n",
        )
        .unwrap();
        let yml = dir.join("a.yml");
        std::fs::write(
            &yml,
            "info:\n  name: Dash\n  type: app\n  seq: 2\ncode: |-\n  <h1>Hello</h1>\n",
        )
        .unwrap();

        let source = read(&bru).unwrap();
        assert_eq!(
            source.code,
            "<h1>Hello</h1>\n<script>\n  bru.ctx.log(\"x\");\n</script>"
        );
        assert!(source.enabled && !source.standalone);
        write(&bru, "<p>\n  two\n</p>\n", false).unwrap();
        assert_eq!(read(&bru).unwrap().code, "<p>\n  two\n</p>");
        assert!(!read(&bru).unwrap().enabled);
        assert!(std::fs::read_to_string(&bru)
            .unwrap()
            .contains("url: http://x/y"));

        let source = read(&yml).unwrap();
        assert_eq!((source.name.as_str(), source.standalone), ("Dash", true));
        assert_eq!(source.code, "<h1>Hello</h1>");
        write(&yml, "<h2>Bye</h2>", true).unwrap();
        let text = std::fs::read_to_string(&yml).unwrap();
        assert!(
            text.contains("code:") && text.contains("<h2>Bye</h2>"),
            "{text}"
        );
        assert!(
            text.contains("type: app") && !text.contains("enabled"),
            "{text}"
        );

        let request = dir.join("r2.yml");
        std::fs::write(
            &request,
            "info:\n  name: R\n  type: http\n  seq: 1\nhttp:\n  method: GET\n  url: http://x\n",
        )
        .unwrap();
        write(&request, "<b>hi</b>", true).unwrap();
        let source = read(&request).unwrap();
        assert_eq!((source.code.as_str(), source.enabled), ("<b>hi</b>", true));
        write(&request, "", true).unwrap();
        assert!(!std::fs::read_to_string(&request).unwrap().contains("app:"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn only_the_holder_of_the_key_gets_in() {
        let dir = std::env::temp_dir().join(format!("brusso-appserve-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("opencollection.yml"),
            "opencollection: 1.0.0\ninfo:\n  name: T\n",
        )
        .unwrap();
        let app = dir.join("a.yml");
        std::fs::write(
            &app,
            "info:\n  name: A\n  type: app\n  seq: 1\ncode: <p>hi</p>\n",
        )
        .unwrap();
        let client = brusso_http::Client::builder().build().unwrap();
        let mut context = Context::new(client.clone());
        context.root = Some(dir.canonicalize().unwrap());
        context.secrets = vec![("password".into(), "s3cret-value".into())];
        context.global = vec![("host".into(), "example".into())];
        let served = App::start(app, context).await.unwrap();

        let get = |url: String| brusso_http::Request {
            method: "GET".into(),
            url,
            ..brusso_http::Request::default()
        };
        let page = client.send(&get(served.url())).await.unwrap();
        assert_eq!(page.status, 200);
        assert_eq!(page.header("referrer-policy"), Some("no-referrer"));
        let text = page.text().to_string();
        assert!(text.contains("<p>hi</p>") && text.contains("example"));
        assert!(!text.contains("s3cret-value"), "secret values stay here");

        let base = served.url().split("/?").next().unwrap().to_string();
        for url in [base.clone(), format!("{base}/?token=wrong")] {
            assert_eq!(client.send(&get(url)).await.unwrap().status, 403);
        }
        let mut other_host = get(served.url());
        other_host.headers = vec![("host".into(), "evil.example".into())];
        assert_eq!(client.send(&other_host).await.unwrap().status, 403);

        let token = served.url().split("token=").nth(1).unwrap().to_string();
        let api = |token: &str, body: &str| brusso_http::Request {
            method: "POST".into(),
            url: format!("{base}{API}"),
            headers: vec![(TOKEN_HEADER.into(), token.into())],
            body: Some(brusso_http::Body::Bytes(body.as_bytes().to_vec())),
            ..brusso_http::Request::default()
        };
        let list = "{\"method\":\"listRequests\"}";
        assert_eq!(client.send(&api("no", list)).await.unwrap().status, 403);
        assert_eq!(client.send(&api(&token, list)).await.unwrap().status, 200);
        let outside = "{\"method\":\"run\",\"params\":{\"pathname\":\"/etc/hostname\"}}";
        let reply = client.send(&api(&token, outside)).await.unwrap();
        assert_eq!(reply.status, 400);
        assert!(reply.text().contains("no such request"), "{}", reply.text());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
