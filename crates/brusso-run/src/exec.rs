//! Running one request the way Bruno does: inherited settings, pre-request
//! scripts, the exchange, then post-response variables, scripts, assertions
//! and tests.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};

use brusso_bru::{Block, Content, Document, Entry, Environment, Item, Node};
use brusso_http::{prepare_in, Body, Client, PartData, Request, Response, Variables};
use brusso_script::{
    Host, Input, Job, Log, Output, PathParam, Scopes, ScriptRequest, ScriptResponse, TestResult,
    Variable,
};
use serde_json::{Map, Value};
use tokio::runtime::Handle;

use crate::codegen;
use crate::collection::{self, read_document};
use crate::draft;
use crate::inherit::Chain;
use crate::network::{self, NetworkConfig};

/// How deep `bru.runRequest` may nest.
const MAX_NESTING: u8 = 5;

/// What scripts keep between requests while the application runs.
#[derive(Debug, Clone, Default)]
pub struct State(Arc<Mutex<Stored>>);

#[derive(Debug, Default)]
struct Stored {
    runtime: Map<String, Value>,
    /// `bru.setGlobalEnvVar` changes, under one empty key; `null` is a
    /// deleted name.
    global: std::collections::HashMap<&'static str, Map<String, Value>>,
    /// `bru.setEnvVar` changes per environment; `None` is a deleted name.
    env: std::collections::HashMap<String, Map<String, Value>>,
    collection: std::collections::HashMap<PathBuf, Map<String, Value>>,
    /// The data row of the runner's current iteration.
    data: Map<String, Value>,
}

/// Records what `after` changed compared to `before`; `null` marks a removal.
fn record(
    changes: &mut Map<String, Value>,
    before: &Map<String, Value>,
    after: &Map<String, Value>,
) {
    for (name, value) in after {
        if before.get(name) != Some(value) {
            changes.insert(name.clone(), value.clone());
        }
    }
    for name in before.keys() {
        if !after.contains_key(name) {
            changes.insert(name.clone(), Value::Null);
        }
    }
}

fn overlay(base: &mut Map<String, Value>, changes: Option<&Map<String, Value>>) {
    for (name, value) in changes.into_iter().flatten() {
        if value.is_null() {
            base.remove(name);
        } else {
            base.insert(name.clone(), value.clone());
        }
    }
}

impl State {
    fn lock(&self) -> MutexGuard<'_, Stored> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Forgets everything scripts have set.
    pub fn clear(&self) {
        *self.lock() = Stored::default();
    }

    /// Sets the data row that runner requests see.
    pub(crate) fn set_data(&self, data: Map<String, Value>) {
        self.lock().data = data;
    }

    /// `bru.setVar` from outside a script.
    pub(crate) fn set_runtime(&self, name: &str, value: Value) {
        self.lock().runtime.insert(name.to_string(), value);
    }

    pub fn runtime_vars(&self) -> Map<String, Value> {
        self.lock().runtime.clone()
    }
}

/// Where and how a request runs.
#[derive(Clone)]
pub struct Context {
    pub client: Client,
    /// Client certificates given besides the collection's own.
    pub certificates: Vec<network::CertConfig>,
    /// The collection folder.
    pub root: Option<PathBuf>,
    pub collection_name: String,
    pub env_name: Option<String>,
    pub environment: Option<Environment>,
    /// Values of the environment's secret variables, which are not in the file.
    pub secrets: Vec<(String, String)>,
    /// The variables of the chosen global environment.
    pub global: Vec<(String, String)>,
    /// Which of the global variables are secrets.
    pub global_secrets: Vec<String>,
    /// Answers to the `{{?name}}` questions, by `?name`.
    pub prompts: Vec<(String, String)>,
    pub state: State,
    /// Whether scripts, assertions and tests run at all.
    pub scripts: bool,
    /// Used when the request's `settings` block has no time limit.
    pub timeout_ms: u64,
    /// Values for this send only; they win over every other scope.
    pub overrides: Map<String, Value>,
    /// The environment's secrets that a secret manager holds.
    pub external: Option<Arc<crate::secrets::Source>>,
    /// Told about an event stream while it is open.
    pub stream: Option<brusso_http::StreamListener>,
    /// The runner's iteration and how many there are; `None` outside it.
    pub iteration: Option<(usize, usize)>,
}

impl Context {
    pub fn new(client: Client) -> Self {
        Context {
            client,
            certificates: Vec::new(),
            root: None,
            collection_name: String::new(),
            env_name: None,
            environment: None,
            secrets: Vec::new(),
            global: Vec::new(),
            global_secrets: Vec::new(),
            prompts: Vec::new(),
            state: State::default(),
            scripts: true,
            timeout_ms: 0,
            overrides: Map::new(),
            external: None,
            stream: None,
            iteration: None,
        }
    }
}

/// What a WebSocket connection is opened with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// Variables with no value.
    pub unresolved: Vec<String>,
}

/// The request that went out.
#[derive(Debug, Clone)]
pub struct Sent {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// A readable description of the body.
    pub body: String,
}

/// Everything one run produced.
#[derive(Debug, Clone, Default)]
pub struct Outcome {
    pub response: Option<Response>,
    /// Why there is no response.
    pub error: Option<String>,
    pub sent: Option<Sent>,
    pub warnings: Vec<String>,
    pub assertions: Vec<TestResult>,
    pub tests: Vec<TestResult>,
    pub script_errors: Vec<String>,
    pub logs: Vec<Log>,
    /// A pre-request script asked not to send it.
    pub skipped: bool,
    /// `setNextRequest`; `Some(None)` ends the run.
    pub next: Option<Option<String>>,
    pub stop: bool,
}

impl Outcome {
    /// Sent, answered, and nothing failed.
    pub fn passed(&self) -> bool {
        self.error.is_none()
            && self.script_errors.is_empty()
            && self.results().all(TestResult::passed)
    }

    pub fn results(&self) -> impl Iterator<Item = &TestResult> {
        self.assertions.iter().chain(&self.tests)
    }

    fn absorb(&mut self, output: &Output, stage: &str) {
        self.logs.extend(output.logs.iter().cloned());
        self.script_errors
            .extend(output.errors.iter().map(|e| format!("{stage}: {e}")));
        if output.next_set {
            self.next = Some(output.next.clone());
        }
        self.stop |= output.stop;
    }
}

fn text_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn pairs(map: impl IntoIterator<Item = (String, String)>) -> Map<String, Value> {
    map.into_iter()
        .map(|(n, v)| (n, Value::String(v)))
        .collect()
}

fn enabled(list: Vec<brusso_bru::KeyValue>) -> impl Iterator<Item = (String, String)> {
    list.into_iter()
        .filter(|v| v.enabled)
        .map(|v| (v.name, v.value))
}

/// The variable scopes before any script has run.
fn scopes(context: &Context, chain: &Chain, request: &Document) -> Scopes {
    let env_name = context.env_name.clone().unwrap_or_default();
    let stored = context.state.lock();
    let mut collection = pairs(
        chain
            .collection
            .iter()
            .flat_map(|d| enabled(d.request_vars())),
    );
    let root = context.root.clone().unwrap_or_default();
    overlay(&mut collection, stored.collection.get(&root));
    let mut env = pairs(
        context
            .environment
            .iter()
            .flat_map(|e| enabled(e.variables.clone())),
    );
    env.extend(pairs(context.secrets.clone()));
    env.extend(pairs(context.external.iter().flat_map(|s| s.values())));
    overlay(&mut env, stored.env.get(&env_name));
    let mut global = pairs(context.global.clone());
    overlay(&mut global, stored.global.get(""));
    Scopes {
        global,
        collection,
        env,
        folder: pairs(chain.folders.iter().flat_map(|d| enabled(d.request_vars()))),
        request: pairs(enabled(request.request_vars())),
        runtime: stored.runtime.clone(),
        data: {
            let mut data = context
                .iteration
                .map(|_| stored.data.clone())
                .unwrap_or_default();
            data.extend(context.overrides.clone());
            data
        },
        process_env: pairs(context.root.iter().flat_map(|r| collection::dotenv(r))),
    }
}

/// Keeps what scripts changed for later requests.
fn remember(context: &Context, before: &Scopes, after: &Scopes) {
    let env_name = context.env_name.clone().unwrap_or_default();
    let root = context.root.clone().unwrap_or_default();
    let mut stored = context.state.lock();
    stored.runtime = after.runtime.clone();
    if context.iteration.is_some() {
        stored.data = after.data.clone();
    }
    record(
        stored.global.entry("").or_default(),
        &before.global,
        &after.global,
    );
    record(
        stored.env.entry(env_name).or_default(),
        &before.env,
        &after.env,
    );
    record(
        stored.collection.entry(root).or_default(),
        &before.collection,
        &after.collection,
    );
}

fn variables(scopes: &Scopes) -> Variables {
    let mut all = Variables::new();
    for scope in [
        &scopes.global,
        &scopes.collection,
        &scopes.env,
        &scopes.folder,
        &scopes.request,
        &scopes.runtime,
        &scopes.data,
    ] {
        all.extend(scope.iter().map(|(n, v)| (n.clone(), text_of(v))));
    }
    all.extend(
        scopes
            .process_env
            .iter()
            .map(|(n, v)| (format!("process.env.{n}"), text_of(v))),
    );
    all
}

/// A variable a request can use, and where its value comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariableInfo {
    pub name: String,
    pub value: String,
    pub source: &'static str,
    pub secret: bool,
}

/// The labels of the `{{?label}}` questions in `text`, in order.
pub fn prompt_names(text: &str) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        rest = &rest[start + 2..];
        let Some(end) = rest.find("}}") else {
            break;
        };
        if let Some(name) = rest[..end].trim().strip_prefix('?') {
            if !name.is_empty() && !names.iter().any(|n| n == name) {
                names.push(name.to_string());
            }
        }
    }
    names
}

const TEXT_MODES: [&str; 4] = ["json", "text", "xml", "sparql"];

fn script_request(context: &Context, doc: &Document) -> ScriptRequest {
    let mode = doc.body_mode().to_string();
    let settings = doc.settings();
    ScriptRequest {
        name: doc.name().unwrap_or_default().to_string(),
        method: doc.method().unwrap_or_default(),
        url: doc.url().unwrap_or_default().to_string(),
        headers: enabled(doc.headers()).collect(),
        body: TEXT_MODES
            .contains(&mode.as_str())
            .then(|| doc.body(&mode).unwrap_or_default().to_string()),
        body_mode: mode,
        auth_mode: doc.auth_mode().to_string(),
        timeout: settings.timeout_ms.unwrap_or(context.timeout_ms),
        max_redirects: settings.max_redirects.unwrap_or(5),
        tags: doc.tags(),
        path_params: enabled(doc.path_params())
            .map(|(name, value)| PathParam { name, value })
            .collect(),
    }
}

/// Puts what a pre-request script changed back into the request.
fn apply(doc: &mut Document, output: &Output) {
    if let Some(method) = &output.method {
        draft::set_method(doc, method);
    }
    if let Some(url) = &output.url {
        draft::set_url(doc, url);
    }
    if let Some(headers) = &output.headers {
        let rows: Vec<brusso_bru::KeyValue> = headers
            .iter()
            .map(|(name, value)| brusso_bru::KeyValue {
                name: name.clone(),
                value: value.clone(),
                enabled: true,
                description: String::new(),
            })
            .collect();
        draft::set_rows(doc, "headers", &rows);
    }
    if let Some(body) = &output.body {
        let mut mode = doc.body_mode().to_string();
        if !TEXT_MODES.contains(&mode.as_str()) {
            mode = if serde_json::from_str::<Value>(body).is_ok() {
                "json".to_string()
            } else {
                "text".to_string()
            };
            draft::set_body_mode(doc, &mode);
        }
        draft::set_body(doc, &mode, body);
    }
    if let Some(timeout) = output.timeout {
        draft::set_field(doc, "settings", "timeout", &timeout.to_string());
    }
    if let Some(redirects) = output.max_redirects {
        draft::set_field(doc, "settings", "maxRedirects", &redirects.to_string());
    }
}

fn describe(request: &Request, sent_headers: &[(String, String)]) -> Sent {
    let body = match &request.body {
        None => String::new(),
        Some(Body::Bytes(bytes)) => {
            let text = String::from_utf8_lossy(bytes);
            let mut shown: String = text.chars().take(4000).collect();
            if shown.len() < text.len() {
                shown.push('…');
            }
            shown
        }
        Some(Body::Multipart { parts, .. }) => parts
            .iter()
            .map(|part| match &part.data {
                PartData::Text(text) => format!("{}: {text}", part.name),
                PartData::File(path) => format!("{}: @{}", part.name, path.display()),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        Some(Body::File(path)) => format!("@{}", path.display()),
    };
    Sent {
        method: request.method.clone(),
        url: request.url.clone(),
        headers: sent_headers.to_vec(),
        body,
    }
}

/// Runs a script job off the async threads.
async fn script(context: &Context, input: Input, job: Job, depth: u8) -> Output {
    let host = Arc::new(ScriptHost {
        context: context.clone(),
        handle: Handle::current(),
        depth,
    });
    let vars = input.vars.clone();
    tokio::task::spawn_blocking(move || brusso_script::run(&input, &job, host))
        .await
        .unwrap_or_else(|e| Output {
            vars,
            errors: vec![brusso_script::ScriptError {
                name: "Error".into(),
                message: e.to_string(),
            }],
            ..Output::default()
        })
}

struct ScriptHost {
    context: Context,
    handle: Handle,
    depth: u8,
}

fn response_json(response: &Response) -> Value {
    let headers: Map<String, Value> = response
        .headers
        .iter()
        .map(|(n, v)| (n.clone(), Value::String(v.clone())))
        .collect();
    serde_json::json!({
        "status": response.status,
        "statusText": response.status_text,
        "headers": headers,
        "body": response.text(),
        "responseTime": response.elapsed_ms() as u64,
    })
}

impl Host for ScriptHost {
    fn send(&self, request: &str) -> Result<String, String> {
        let spec: Value = serde_json::from_str(request).map_err(|e| e.to_string())?;
        let url = spec["url"].as_str().unwrap_or_default();
        let url = if url.contains("://") {
            url.to_string()
        } else {
            format!("http://{url}")
        };
        let headers = spec["headers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| Some((p[0].as_str()?.to_string(), p[1].as_str()?.to_string())))
            .collect();
        let mut request = Request {
            method: spec["method"].as_str().unwrap_or("GET").to_string(),
            url,
            headers,
            body: spec["body"]
                .as_str()
                .map(|b| Body::Bytes(b.as_bytes().to_vec())),
            ..Request::default()
        };
        // A script cannot hang the application on a silent server.
        let timeout = spec["timeout"]
            .as_u64()
            .filter(|t| *t > 0)
            .unwrap_or(60_000);
        request.options.timeout = Some(std::time::Duration::from_millis(timeout));
        let response = self
            .handle
            .block_on(self.context.client.send(&request))
            .map_err(|e| e.to_string())?;
        Ok(response_json(&response).to_string())
    }

    fn run(&self, path: &str) -> Result<String, String> {
        if self.depth >= MAX_NESTING {
            return Err("bru.runRequest is nested too deeply".to_string());
        }
        let root = self.context.root.as_ref().ok_or("no collection is open")?;
        let mut file = root.join(path);
        let extension = crate::format::Format::of_collection(root).extension();
        if file.extension().is_none_or(|e| e != extension) {
            file.as_mut_os_string().push(format!(".{extension}"));
        }
        let file = file
            .canonicalize()
            .ok()
            .filter(|f| f.starts_with(root))
            .ok_or_else(|| format!("there is no request `{path}` in the collection"))?;
        let document = read_document(&file)?;
        let outcome = self.handle.block_on(self.context.execute_nested(
            &file,
            &document,
            self.depth + 1,
        ));
        match outcome.response {
            Some(response) => Ok(response_json(&response).to_string()),
            None => Err(outcome
                .error
                .unwrap_or_else(|| "the request was skipped".into())),
        }
    }
}

impl Context {
    /// Fetches the environment's secrets from its secret manager, for uses
    /// that do not go through [`Context::execute`]. Returns what went wrong.
    pub async fn fetch_secrets(&self) -> Vec<String> {
        let Some(source) = &self.external else {
            return Vec::new();
        };
        let values = variables(&scopes(self, &Chain::default(), &Document::default()));
        source.ensure(&self.client, &values).await
    }

    /// What `{{name}}` can stand for in `request`, whose file is `path`,
    /// before any script runs. Later scopes replace earlier ones.
    pub fn variable_list(&self, path: &Path, request: &Document) -> Vec<VariableInfo> {
        let chain = match &self.root {
            Some(root) => Chain::load(root, path),
            None => Chain::default(),
        };
        let scopes = scopes(self, &chain, request);
        let external = self.external.iter().flat_map(|s| s.values());
        let external: Vec<String> = external.map(|(name, _)| name).collect();
        let secret = |name: &str| {
            self.secrets.iter().any(|(n, _)| n == name) || external.iter().any(|n| n == name)
        };
        let mut all: BTreeMap<String, VariableInfo> = BTreeMap::new();
        let layers = [
            ("global", &scopes.global),
            ("collection", &scopes.collection),
            ("environment", &scopes.env),
            ("folder", &scopes.folder),
            ("request", &scopes.request),
            ("runtime", &scopes.runtime),
        ];
        for (source, layer) in layers {
            for (name, value) in layer {
                all.insert(
                    name.clone(),
                    VariableInfo {
                        name: name.clone(),
                        value: text_of(value),
                        source,
                        secret: (source == "environment" && secret(name))
                            || (source == "global" && self.global_secrets.contains(name)),
                    },
                );
            }
        }
        for (name, value) in &scopes.process_env {
            let name = format!("process.env.{name}");
            all.insert(
                name.clone(),
                VariableInfo {
                    name,
                    value: text_of(value),
                    source: ".env",
                    secret: true,
                },
            );
        }
        all.into_values().collect()
    }

    /// The questions to answer before `request` can be sent: `{{?label}}` in
    /// it, in the settings it inherits or in the values of its variables.
    pub fn prompts_of(&self, path: &Path, request: &Document) -> Vec<String> {
        let chain = match &self.root {
            Some(root) => Chain::load(root, path),
            None => Chain::default(),
        };
        let mut text = chain.apply(request).to_bru().unwrap_or_default();
        for variable in self.variable_list(path, request) {
            text.push('\n');
            text.push_str(&variable.value);
        }
        prompt_names(&text)
    }

    /// `request` as code, with the variables it has before any script runs.
    pub fn snippet(
        &self,
        path: &Path,
        request: &Document,
        language: codegen::Language,
    ) -> Result<String, String> {
        let chain = match &self.root {
            Some(root) => Chain::load(root, path),
            None => Chain::default(),
        };
        let effective = chain.apply(request);
        let mut values = variables(&scopes(self, &chain, request));
        values.extend(self.prompts.clone());
        let prepared =
            prepare_in(&effective, &values, self.root.as_deref()).map_err(|e| e.to_string())?;
        Ok(codegen::generate(&prepared.request, language))
    }

    /// Where a WebSocket or gRPC request connects, and the headers or metadata
    /// it sends: with variables, inherited headers and authorisation applied.
    pub fn socket_target(&self, path: &Path, request: &Document) -> Result<Target, String> {
        let chain = match &self.root {
            Some(root) => Chain::load(root, path),
            None => Chain::default(),
        };
        let mut values = variables(&scopes(self, &chain, request));
        values.extend(self.prompts.clone());
        // The preparation of an HTTP request is what is wanted here too, so
        // the address goes through it as `http`.
        let block = crate::protocols::block(request).ok_or("this is an HTTP request")?;
        let address = brusso_http::interpolate(crate::protocols::url(request), &values);
        let written = address.text.trim();
        let (scheme, rest) = written.split_once("://").unwrap_or(("", written));
        let secure = matches!(
            scheme.to_ascii_lowercase().as_str(),
            "wss" | "grpcs" | "https"
        );
        let as_http = format!("{}://{rest}", if secure { "https" } else { "http" });
        let mut http = request.clone();
        let auth = request.get(block, "auth").unwrap_or("none");
        http.nodes
            .retain(|node| !matches!(&node.item, Item::Block(b) if b.name == block));
        // gRPC calls its headers metadata.
        if block == "grpc" {
            for node in &mut http.nodes {
                if let Item::Block(found) = &mut node.item {
                    if found.name == "metadata" {
                        found.name = "headers".to_string();
                    }
                }
            }
        }
        http.nodes.push(Node {
            blank_lines_before: 1,
            item: Item::Block(Block {
                name: "get".to_string(),
                content: Content::Dict(vec![Entry::new("url", as_http), Entry::new("auth", auth)]),
            }),
        });
        let effective = chain.apply(&http);
        let prepared =
            prepare_in(&effective, &values, self.root.as_deref()).map_err(|e| e.to_string())?;
        let (scheme, rest) = prepared
            .request
            .url
            .split_once("://")
            .unwrap_or(("http", &prepared.request.url));
        let scheme = match (block, scheme) {
            ("ws", "https") => "wss",
            ("ws", _) => "ws",
            (_, "https") => "grpcs",
            _ => "grpc",
        };
        let url = format!("{scheme}://{rest}");
        let mut unresolved = address.unresolved;
        unresolved.extend(prepared.unresolved);
        Ok(Target {
            url,
            headers: prepared.request.headers,
            unresolved: unresolved.into_iter().collect(),
        })
    }

    /// The client for the request in `path`: with the collection's proxy and
    /// client certificates, for a WebSocket or gRPC connection.
    pub fn connection(&self, path: &Path, request: &Document) -> Client {
        let chain = match &self.root {
            Some(root) => Chain::load(root, path),
            None => Chain::default(),
        };
        self.connected(&chain, request).client
    }

    /// `text` with the variables of the request in `path` filled in.
    pub fn filled(&self, path: &Path, request: &Document, text: &str) -> String {
        let chain = match &self.root {
            Some(root) => Chain::load(root, path),
            None => Chain::default(),
        };
        let mut values = variables(&scopes(self, &chain, request));
        values.extend(self.prompts.clone());
        brusso_http::interpolate(text, &values).text
    }

    /// Runs `request`, whose file is `path`. Needs a Tokio runtime.
    pub async fn execute(&self, path: &Path, request: &Document) -> Outcome {
        self.execute_nested(path, request, 0).await
    }

    fn execute_nested<'a>(
        &'a self,
        path: &'a Path,
        request: &'a Document,
        depth: u8,
    ) -> Pin<Box<dyn Future<Output = Outcome> + Send + 'a>> {
        Box::pin(self.run_request(path, request, depth))
    }

    /// This context with the collection's certificates and proxy.
    fn connected(&self, chain: &Chain, request: &Document) -> Context {
        let mut context = self.clone();
        if let Some(root) = &self.root {
            let mut config = network::read(root);
            config.certificates.extend(self.certificates.clone());
            if config != NetworkConfig::default() {
                let mut values = variables(&scopes(self, chain, request));
                values.extend(self.prompts.clone());
                context.client = self.client.with_network(config.resolve(root, &values));
            }
        }
        context
    }

    async fn run_request(&self, path: &Path, request: &Document, depth: u8) -> Outcome {
        let mut outcome = Outcome::default();
        let chain = match &self.root {
            Some(root) => Chain::load(root, path),
            None => Chain::default(),
        };
        outcome.warnings.extend(chain.warnings.iter().cloned());
        if let Some(source) = &self.external {
            let values = variables(&scopes(self, &chain, request));
            let errors = source.ensure(&self.client, &values).await;
            outcome
                .warnings
                .extend(errors.into_iter().map(|e| format!("secret manager: {e}")));
        }
        let connected = self.connected(&chain, request);
        let context = &connected;
        let mut effective = chain.apply(request);
        let before = scopes(self, &chain, request);
        let sequential = self
            .root
            .as_ref()
            .is_some_and(|r| collection::manifest(r).sequential_scripts);
        let sources = |pick: fn(&Document) -> &str, sandwich: bool| -> Vec<String> {
            let mut list: Vec<String> = chain
                .documents()
                .chain([request])
                .map(|d| pick(d).to_string())
                .collect();
            if sandwich && !sequential {
                list.reverse();
            }
            list.retain(|s| !s.trim().is_empty());
            list
        };

        let mut input = Input {
            req: script_request(self, &effective),
            res: None,
            vars: before.clone(),
            env_name: self.env_name.clone(),
            collection_name: self.collection_name.clone(),
            collection_path: self
                .root
                .as_ref()
                .map(|r| r.display().to_string())
                .unwrap_or_default(),
            cookies: context
                .client
                .cookies_for(effective.url().unwrap_or_default()),
            execution_mode: match self.iteration {
                Some(_) => "runner",
                None => "standalone",
            }
            .to_string(),
            iteration_index: self.iteration.map_or(0, |i| i.0),
            total_iterations: self.iteration.map_or(1, |i| i.1),
            assertions: Vec::new(),
        };

        let pre = Job {
            scripts: sources(Document::pre_request_script, false),
            ..Job::default()
        };
        if self.scripts && !pre.is_empty() {
            let output = script(context, input.clone(), pre, depth).await;
            outcome.absorb(&output, "pre-request");
            outcome.tests.extend(output.results.iter().cloned());
            input.vars = output.vars.clone();
            remember(self, &before, &input.vars);
            if !output.errors.is_empty() {
                outcome.error = Some("not sent: the pre-request script failed".to_string());
                return outcome;
            }
            if output.skip {
                outcome.skipped = true;
                return outcome;
            }
            apply(&mut effective, &output);
            input.req = script_request(self, &effective);
        }

        if effective.settings().timeout_ms.is_none() && self.timeout_ms > 0 {
            draft::set_field(
                &mut effective,
                "settings",
                "timeout",
                &self.timeout_ms.to_string(),
            );
        }
        let mut values = variables(&input.vars);
        values.extend(self.prompts.clone());
        let prepared = prepare_in(&effective, &values, self.root.as_deref());
        let prepared = match prepared {
            Ok(prepared) => prepared,
            Err(error) => {
                outcome.error = Some(error.to_string());
                return outcome;
            }
        };
        // A variable left in the address cannot be sent anywhere.
        let address = effective.url().unwrap_or_default();
        if let Some(name) = prepared
            .unresolved
            .iter()
            .find(|name| address.contains(&format!("{{{{{name}}}}}")))
        {
            outcome.error = Some(format!(
                "The URL uses {{{{{name}}}}}, which has no value. \
                 Choose an environment that defines it."
            ));
            return outcome;
        }
        outcome.warnings.extend(prepared.warnings);
        if !prepared.unresolved.is_empty() {
            let names: Vec<_> = prepared.unresolved.into_iter().collect();
            outcome
                .warnings
                .push(format!("unresolved variables: {}", names.join(", ")));
        }

        outcome.sent = Some(describe(&prepared.request, &prepared.request.headers));
        let watch = self.stream.as_ref();
        let response = match context.client.send_watched(&prepared.request, watch).await {
            Ok(response) => response,
            Err(error) => {
                outcome.error = Some(error.to_string());
                return outcome;
            }
        };
        if let Some(sent) = &mut outcome.sent {
            sent.headers = response.sent_headers.clone();
        }
        outcome.response = Some(response);
        if !self.scripts {
            return outcome;
        }

        let response = outcome.response.as_ref();
        input.res = response.map(|r| ScriptResponse {
            status: r.status,
            status_text: r.status_text.clone(),
            headers: r.headers.clone(),
            body: r.text().into_owned(),
            response_time: r.elapsed_ms() as u64,
            size: r.size(),
            url: r.url.clone(),
        });
        input.req.url = prepared.request.url.clone();
        input.cookies = context.client.cookies_for(&prepared.request.url);
        let start = input.vars.clone();

        let variables: Vec<Variable> = chain
            .merged(request, "vars:post-response", false)
            .into_iter()
            .map(|v| Variable {
                name: v.name.trim_start_matches('@').to_string(),
                value: v.value,
            })
            .collect();
        let assertions: Vec<Variable> = request
            .assertions()
            .into_iter()
            .filter(|a| a.enabled)
            .map(|a| Variable {
                name: a.name,
                value: a.value,
            })
            .collect();
        let steps = [
            (
                "vars:post-response",
                Job {
                    variables,
                    ..Job::default()
                },
            ),
            (
                "post-response",
                Job {
                    scripts: sources(Document::post_response_script, true),
                    ..Job::default()
                },
            ),
            (
                "assert",
                Job {
                    assertions,
                    ..Job::default()
                },
            ),
            (
                "tests",
                Job {
                    scripts: sources(Document::tests, true),
                    ..Job::default()
                },
            ),
        ];
        for (stage, job) in steps {
            if job.is_empty() {
                continue;
            }
            input.assertions = outcome.assertions.clone();
            let output = script(context, input.clone(), job, depth).await;
            outcome.absorb(&output, stage);
            if stage == "assert" {
                outcome.assertions = output.results.clone();
            } else {
                outcome.tests.extend(output.results.iter().cloned());
            }
            input.vars = output.vars.clone();
            if let (Some(body), Some(res)) = (output.response_body, input.res.as_mut()) {
                res.body = body;
            }
        }
        remember(self, &start, &input.vars);
        outcome
    }
}
