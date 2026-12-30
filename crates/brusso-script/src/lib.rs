//! Runs Bruno's scripts, tests, assertions and post-response variables.
//!
//! Each run gets a fresh QuickJS interpreter. The script sees only the state
//! passed in ([`Input`]); it can reach the network through [`Host`] and read
//! the JavaScript files of its collection, nothing else.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rand::RngCore as _;
use rquickjs::{CatchResultExt as _, Context, Function, Promise, Runtime};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

const PRELUDE: &str = include_str!("../js/prelude.js");
/// Libraries a script may `require`, all MIT licensed; see `vendor/`.
const LIBRARIES: [(&str, &str); 4] = [
    ("chai", include_str!("../vendor/chai.js")),
    ("lodash", include_str!("../vendor/lodash.min.js")),
    ("crypto-js", include_str!("../vendor/crypto-js.js")),
    ("moment", include_str!("../vendor/moment.min.js")),
];
/// Time a script may compute before it is stopped. Waiting does not count.
const COMPUTE_LIMIT: Duration = Duration::from_secs(20);
/// Longest single `bru.sleep`.
const MAX_SLEEP: u64 = 60_000;
const MEMORY_LIMIT: usize = 256 * 1024 * 1024;

/// What a script can ask of the application.
pub trait Host: Send + Sync {
    /// `bru.sendRequest`: a JSON request in, a JSON response out.
    fn send(&self, request: &str) -> Result<String, String> {
        let _ = request;
        Err("sending requests is not available here".to_string())
    }

    /// `bru.runRequest`: runs another request of the collection.
    fn run(&self, path: &str) -> Result<String, String> {
        let _ = path;
        Err("bru.runRequest is not available here".to_string())
    }
}

/// A host that offers nothing.
pub struct NoHost;

impl Host for NoHost {}

/// The variable scopes. Later ones win: global, collection, environment,
/// folder, request, runtime.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Scopes {
    pub global: Map<String, Value>,
    pub collection: Map<String, Value>,
    pub env: Map<String, Value>,
    pub folder: Map<String, Value>,
    pub request: Map<String, Value>,
    pub runtime: Map<String, Value>,
    pub process_env: Map<String, Value>,
    /// The row of the runner's data file for this iteration. It wins over
    /// every other scope.
    pub data: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct PathParam {
    pub name: String,
    pub value: String,
}

/// The request as written, variables not yet filled in.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptRequest {
    pub name: String,
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub body_mode: String,
    pub auth_mode: String,
    /// Milliseconds; 0 means no limit.
    pub timeout: u64,
    pub max_redirects: u32,
    pub tags: Vec<String>,
    pub path_params: Vec<PathParam>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScriptResponse {
    pub status: u16,
    pub status_text: String,
    pub headers: Vec<(String, String)>,
    pub body: String,
    pub response_time: u64,
    pub size: usize,
    pub url: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Input {
    pub req: ScriptRequest,
    pub res: Option<ScriptResponse>,
    pub vars: Scopes,
    pub env_name: Option<String>,
    pub collection_name: String,
    pub collection_path: String,
    /// The `Cookie` header for the request's URL.
    pub cookies: Option<String>,
    /// `runner` or `standalone`.
    pub execution_mode: String,
    /// The runner's iteration, counted from 0.
    pub iteration_index: usize,
    pub total_iterations: usize,
    /// Results of the `assert` block, for `bru.getAssertionResults`.
    pub assertions: Vec<TestResult>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Variable {
    pub name: String,
    pub value: String,
}

/// What to evaluate, in this order.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Job {
    /// Script sources, each in its own function scope.
    pub scripts: Vec<String>,
    /// `vars:post-response`: names and JavaScript expressions.
    pub variables: Vec<Variable>,
    /// The `assert` block: expressions and `operator value`.
    pub assertions: Vec<Variable>,
}

impl Job {
    pub fn is_empty(&self) -> bool {
        self.scripts.iter().all(|s| s.trim().is_empty())
            && self.variables.is_empty()
            && self.assertions.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TestResult {
    pub description: String,
    /// `pass` or `fail`.
    pub status: String,
    pub error: Option<String>,
}

impl TestResult {
    pub fn passed(&self) -> bool {
        self.status == "pass"
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Log {
    pub level: String,
    pub text: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ScriptError {
    pub name: String,
    pub message: String,
}

impl std::fmt::Display for ScriptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.name, self.message)
    }
}

/// What the script changed and reported. `None` means untouched.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Output {
    pub url: Option<String>,
    pub method: Option<String>,
    pub headers: Option<Vec<(String, String)>>,
    pub body: Option<String>,
    pub timeout: Option<u64>,
    pub max_redirects: Option<u32>,
    pub response_body: Option<String>,
    pub vars: Scopes,
    pub results: Vec<TestResult>,
    pub logs: Vec<Log>,
    pub errors: Vec<ScriptError>,
    /// `setNextRequest` was called; `next` of `None` ends the run.
    pub next_set: bool,
    pub next: Option<String>,
    pub skip: bool,
    pub stop: bool,
}

#[derive(Deserialize)]
struct ModuleRequest {
    name: String,
    folder: String,
}

/// The source of a library, or of a `.js`/`.json` file inside the collection.
fn module(root: &Path, request: &str) -> Result<String, String> {
    let ModuleRequest { name, folder } =
        serde_json::from_str(request).map_err(|e| e.to_string())?;
    if let Some((_, source)) = LIBRARIES.iter().find(|(n, _)| *n == name) {
        return Ok(serde_json::json!({ "source": source, "folder": "" }).to_string());
    }
    let missing = || format!("Cannot find module '{name}'");
    if !name.starts_with('.') || root.as_os_str().is_empty() {
        return Err(missing());
    }
    let base = root.join(folder).join(&name);
    let candidates: [PathBuf; 4] = [
        base.clone(),
        base.with_extension("js"),
        base.join("index.js"),
        base.with_extension("json"),
    ];
    let file = candidates
        .iter()
        .find(|p| p.is_file())
        .ok_or_else(missing)?;
    // Neither `..` nor a symlink may lead out of the collection.
    let file = file.canonicalize().map_err(|_| missing())?;
    let root = root.canonicalize().map_err(|_| missing())?;
    let inside = file.strip_prefix(&root).map_err(|_| missing())?;
    let folder = inside.parent().unwrap_or(Path::new(""));
    let source = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
    Ok(serde_json::json!({ "source": source, "folder": folder.to_string_lossy() }).to_string())
}

fn failed(vars: &Scopes, message: String) -> Output {
    Output {
        vars: vars.clone(),
        errors: vec![ScriptError {
            name: "Error".to_string(),
            message,
        }],
        ..Output::default()
    }
}

/// Runs `job`. Blocks until it is done, so call it off the UI thread.
pub fn run(input: &Input, job: &Job, host: Arc<dyn Host>) -> Output {
    match try_run(input, job, host) {
        Ok(output) => output,
        Err(message) => failed(&input.vars, message),
    }
}

fn try_run(input: &Input, job: &Job, host: Arc<dyn Host>) -> Result<Output, String> {
    let text = |e: rquickjs::Error| e.to_string();
    let runtime = Runtime::new().map_err(text)?;
    runtime.set_memory_limit(MEMORY_LIMIT);
    let started = Instant::now();
    // Milliseconds spent in host calls, which the limit leaves out.
    let waited = Arc::new(AtomicU64::new(0));
    let seen = waited.clone();
    runtime.set_interrupt_handler(Some(Box::new(move || {
        let waited = Duration::from_millis(seen.load(Ordering::Relaxed));
        started.elapsed().saturating_sub(waited) > COMPUTE_LIMIT
    })));
    let context = Context::full(&runtime).map_err(text)?;
    let state = serde_json::to_string(input).map_err(|e| e.to_string())?;
    let job = serde_json::to_string(job).map_err(|e| e.to_string())?;
    let root = PathBuf::from(&input.collection_path);

    let output = context.with(|ctx| -> Result<String, String> {
        let globals = ctx.globals();
        let call = move |ctx: rquickjs::Ctx<'_>, op: String, arg: String| {
            let began = Instant::now();
            let answer = match op.as_str() {
                "send" => host.send(&arg),
                "run" => host.run(&arg),
                "module" => module(&root, &arg),
                "sleep" => {
                    let ms = arg.parse::<f64>().unwrap_or(0.0) as u64;
                    std::thread::sleep(Duration::from_millis(ms.min(MAX_SLEEP)));
                    Ok(String::new())
                }
                "random" => {
                    let length = arg.parse::<usize>().unwrap_or(0).min(65_536);
                    let mut bytes = vec![0u8; length];
                    rand::thread_rng().fill_bytes(&mut bytes);
                    serde_json::to_string(&bytes).map_err(|e| e.to_string())
                }
                _ => Err(format!("unknown call {op}")),
            };
            waited.fetch_add(began.elapsed().as_millis() as u64, Ordering::Relaxed);
            answer.map_err(|message| rquickjs::Exception::throw_message(&ctx, &message))
        };
        let call = Function::new(ctx.clone(), call).map_err(text)?;
        globals.set("__host", call).map_err(text)?;
        globals.set("__input", state).map_err(text)?;
        ctx.eval::<(), _>(PRELUDE)
            .catch(&ctx)
            .map_err(|e| e.to_string())?;
        let promise: Promise = ctx
            .eval(format!("__run({job})"))
            .catch(&ctx)
            .map_err(|e| e.to_string())?;
        promise
            .finish::<String>()
            .catch(&ctx)
            .map_err(|e| match e.to_string() {
                m if m.contains("dead lock") => {
                    "the script is waiting for something that never happens".to_string()
                }
                m if m.contains("interrupted") => "the script ran for too long".to_string(),
                m => m,
            })
    })?;
    serde_json::from_str(&output).map_err(|e| e.to_string())
}
