//! `brusso run`: the collection runner on the command line. The options and
//! exit codes follow `bru run`.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use brusso_bru::{Environment, KeyValue};
use brusso_http::Client;

use crate::collection::{self, read_document, Collection};
use crate::config::{GlobalEnvironment, Store};
use crate::docs::DocsOptions;
use crate::inherit::Chain;
use crate::report::{self, ReportOptions, Status, Summary};
use crate::secrets::Source;
use crate::{data, requests_in, run_all, Context, Progress, RunItem, RunOptions};

pub const USAGE: &str = "\
Usage: brusso run [files or folders] [options]

Without paths, every request of the collection around the current folder runs.
A folder runs its own requests; add -r for the folders inside it.

  --env NAME                 environment of the collection
  --env-file FILE            environment file (.bru or .json), over --env
  --env-var NAME=VALUE       set or replace a variable (repeatable)
  --global-env NAME          global environment saved in Brusso
  --global-env-var NAME=VALUE
  -r                         include folders inside the given folders
  --csv-file-path FILE       one iteration per row
  --json-file-path FILE      one iteration per object of an array
  --iteration-count N        run N times
  --delay MS                 pause between requests
  --bail                     stop at the first failure
  --secrets-env-file FILE    keys for the environment's secret manager
  --tags A,B                 only requests with one of these tags
  --exclude-tags A,B         skip requests with one of these tags
  --tests-only               only requests with tests or assertions
  --insecure                 do not check TLS certificates
  --cacert FILE              also trust the authorities in this PEM file
  --disable-cookies          neither keep nor send cookies
  --noproxy                  ignore the system proxy
  --client-cert-config FILE  more client certificates, as `bru run` takes them
  -o, --output FILE          write the results to a file
  -f, --format FORMAT        of --output: json (default), junit or html
  --reporter-json FILE       write a JSON report
  --reporter-junit FILE      write a JUnit XML report
  --reporter-html FILE       write an HTML report
  --reporter-skip-all-headers
  --reporter-skip-headers NAME [NAME...]
  --reporter-skip-request-body
  --reporter-skip-response-body
  --reporter-skip-body

Exit code: 0 all passed, 1 a request, assertion or test failed.
";

const FAILED: i32 = 1;
const NO_OUTPUT_DIR: i32 = 2;
const NOT_IN_COLLECTION: i32 = 4;
const NOT_FOUND: i32 = 5;
const NO_ENVIRONMENT: i32 = 6;
const BAD_OVERRIDE: i32 = 8;
const BAD_DATA: i32 = 10;
const NO_GLOBAL_ENVIRONMENT: i32 = 13;
const OTHER: i32 = 255;

#[derive(Debug, Default)]
struct Args {
    paths: Vec<PathBuf>,
    env: Option<String>,
    env_file: Option<PathBuf>,
    client_cert_config: Option<PathBuf>,
    output: Option<PathBuf>,
    format: Option<String>,
    env_vars: Vec<(String, String)>,
    global_env: Option<String>,
    global_env_vars: Vec<(String, String)>,
    recursive: bool,
    data: Option<PathBuf>,
    secrets_env_file: Option<PathBuf>,
    iterations: usize,
    delay: Duration,
    bail: bool,
    tags: Vec<String>,
    exclude_tags: Vec<String>,
    tests_only: bool,
    insecure: bool,
    ca_cert: Option<PathBuf>,
    disable_cookies: bool,
    no_proxy: bool,
    reporter_json: Option<PathBuf>,
    reporter_junit: Option<PathBuf>,
    reporter_html: Option<PathBuf>,
    report: ReportOptions,
    help: bool,
}

/// Why the run cannot go on, and the exit code that says so.
struct Failure(i32, String);

fn pair(text: &str) -> Result<(String, String), Failure> {
    match text.split_once('=') {
        Some((name, value)) if !name.is_empty() => Ok((name.to_string(), value.to_string())),
        _ => Err(Failure(BAD_OVERRIDE, format!("use NAME=VALUE, not {text}"))),
    }
}

fn parse(args: Vec<String>) -> Result<Args, Failure> {
    let mut parsed = Args::default();
    let mut args = args.into_iter().peekable();
    while let Some(arg) = args.next() {
        // `--name=value` is the same as `--name value`.
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag.to_string(), Some(value.into())),
            _ => (arg.clone(), None),
        };
        let mut inline: Option<String> = inline;
        let mut value = || {
            inline
                .take()
                .or_else(|| args.next())
                .ok_or_else(|| Failure(OTHER, format!("{flag} needs a value")))
        };
        let number = |text: String| {
            text.parse::<u64>()
                .map_err(|_| Failure(OTHER, format!("{flag} needs a number, not {text}")))
        };
        let list = |text: String| -> Vec<String> {
            text.split(',')
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_string)
                .collect()
        };
        match flag.as_str() {
            "-h" | "--help" => parsed.help = true,
            "-r" => parsed.recursive = true,
            "--env" => parsed.env = Some(value()?),
            "--env-file" => parsed.env_file = Some(value()?.into()),
            "--client-cert-config" => parsed.client_cert_config = Some(value()?.into()),
            "-o" | "--output" => parsed.output = Some(value()?.into()),
            "-f" | "--format" => parsed.format = Some(value()?),
            "--secrets-env-file" => parsed.secrets_env_file = Some(value()?.into()),
            "--env-var" => parsed.env_vars.push(pair(&value()?)?),
            "--global-env" => parsed.global_env = Some(value()?),
            "--global-env-var" => parsed.global_env_vars.push(pair(&value()?)?),
            "--csv-file-path" | "--json-file-path" => {
                if parsed.data.is_some() {
                    return Err(Failure(OTHER, "give one data file".to_string()));
                }
                parsed.data = Some(value()?.into());
            }
            "--iteration-count" => parsed.iterations = number(value()?)? as usize,
            "--delay" => parsed.delay = Duration::from_millis(number(value()?)?),
            "--bail" => parsed.bail = true,
            "--tags" => parsed.tags = list(value()?),
            "--exclude-tags" => parsed.exclude_tags = list(value()?),
            "--tests-only" => parsed.tests_only = true,
            "--insecure" => parsed.insecure = true,
            "--cacert" => parsed.ca_cert = Some(value()?.into()),
            "--disable-cookies" => parsed.disable_cookies = true,
            "--noproxy" => parsed.no_proxy = true,
            "--reporter-json" => parsed.reporter_json = Some(value()?.into()),
            "--reporter-junit" => parsed.reporter_junit = Some(value()?.into()),
            "--reporter-html" => parsed.reporter_html = Some(value()?.into()),
            "--reporter-skip-all-headers" => parsed.report.skip_all_headers = true,
            "--reporter-skip-headers" => {
                parsed.report.skip_headers.push(value()?);
                while args.peek().is_some_and(|a| !a.starts_with('-')) {
                    parsed.report.skip_headers.extend(args.next());
                }
            }
            "--reporter-skip-request-body" => parsed.report.skip_request_body = true,
            "--reporter-skip-response-body" => parsed.report.skip_response_body = true,
            "--reporter-skip-body" => {
                parsed.report.skip_request_body = true;
                parsed.report.skip_response_body = true;
            }
            other if other.starts_with('-') => {
                return Err(Failure(OTHER, format!("unknown option {other}")));
            }
            _ => parsed.paths.push(arg.into()),
        }
    }
    if let Some(output) = parsed.output.take() {
        let reporter = match parsed.format.as_deref().unwrap_or("json") {
            "json" => &mut parsed.reporter_json,
            "junit" => &mut parsed.reporter_junit,
            "html" => &mut parsed.reporter_html,
            other => {
                return Err(Failure(
                    OTHER,
                    format!("--format is json, junit or html, not {other}"),
                ))
            }
        };
        *reporter = Some(output);
    }
    Ok(parsed)
}

fn collection_root(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|folder| {
            folder.join("bruno.json").is_file() || folder.join("opencollection.yml").is_file()
        })
        .map(Path::to_path_buf)
}

/// The requests the paths name, in the order given.
fn select(
    collection: &Collection,
    paths: &[PathBuf],
    recursive: bool,
) -> Result<Vec<RunItem>, Failure> {
    let all = requests_in(&collection.items, None);
    if paths.is_empty() {
        return Ok(all);
    }
    let mut selected = Vec::new();
    for path in paths {
        let full = path
            .canonicalize()
            .map_err(|_| Failure(NOT_FOUND, format!("not found: {}", path.display())))?;
        let before = selected.len();
        if full.is_dir() {
            selected.extend(
                all.iter()
                    .filter(|item| {
                        item.path.starts_with(&full)
                            && (recursive || item.path.parent() == Some(full.as_path()))
                    })
                    .cloned(),
            );
        } else {
            selected.extend(all.iter().filter(|item| item.path == full).cloned());
            if selected.len() == before {
                return Err(Failure(
                    NOT_FOUND,
                    format!("not an HTTP request of this collection: {}", path.display()),
                ));
            }
        }
    }
    Ok(selected)
}

/// Keeps the items that the tag and test filters let through.
fn filtered(root: &Path, items: Vec<RunItem>, args: &Args) -> Vec<RunItem> {
    if args.tags.is_empty() && args.exclude_tags.is_empty() && !args.tests_only {
        return items;
    }
    items
        .into_iter()
        .filter(|item| {
            // A broken file stays, so that the run reports it.
            let Ok(doc) = read_document(&item.path) else {
                return true;
            };
            let chain = Chain::load(root, &item.path);
            let mut tags = doc.tags();
            tags.extend(chain.folders.iter().flat_map(|d| d.tags()));
            let tagged = |list: &[String]| tags.iter().any(|t| list.contains(t));
            if !args.tags.is_empty() && !tagged(&args.tags) {
                return false;
            }
            if tagged(&args.exclude_tags) {
                return false;
            }
            let has_tests = doc.assertions().iter().any(|a| a.enabled)
                || !doc.tests().trim().is_empty()
                || doc.pre_request_script().contains("test(")
                || doc.post_response_script().contains("test(");
            !args.tests_only || has_tests
        })
        .collect()
}

fn replace(list: &mut Vec<(String, String)>, name: &str, value: &str) {
    list.retain(|(n, _)| n != name);
    list.push((name.to_string(), value.to_string()));
}

/// An environment kept in a file of its own: `.bru`, or Bruno's JSON export.
fn environment_file(path: &Path) -> Result<Environment, String> {
    if path.extension().is_some_and(|e| e == "bru") {
        return read_document(path).map(|doc| Environment::from(&doc));
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let value: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let rows = value
        .get("variables")
        .and_then(serde_json::Value::as_array)
        .ok_or("it has no `variables` list")?;
    let variables = rows
        .iter()
        .filter_map(|row| {
            let name = row.get("name")?.as_str()?.to_string();
            let value = match row.get("value") {
                Some(serde_json::Value::String(text)) => text.clone(),
                Some(serde_json::Value::Null) | None => String::new(),
                Some(other) => other.to_string(),
            };
            let enabled = row.get("enabled").and_then(serde_json::Value::as_bool) != Some(false);
            Some(KeyValue {
                name,
                value,
                enabled,
                description: String::new(),
            })
        })
        .collect();
    Ok(Environment {
        variables,
        ..Environment::default()
    })
}

/// The context of the run, and the secrets given on the command line, which
/// reports must not show either.
fn context(
    collection: &Collection,
    store: &Store,
    args: &Args,
) -> Result<(Context, Vec<String>), Failure> {
    let mut builder = Client::builder()
        .verify_tls(!args.insecure)
        .cookies(!args.disable_cookies);
    if args.no_proxy {
        builder = builder.no_proxy();
    }
    if let Some(path) = &args.ca_cert {
        let pem = std::fs::read(path)
            .map_err(|e| Failure(NOT_FOUND, format!("cannot read {}: {e}", path.display())))?;
        builder = builder.authorities(pem);
    }
    let client = builder
        .build()
        .map_err(|e| Failure(OTHER, format!("cannot create the HTTP client: {e}")))?;
    let mut context = Context::new(client);
    if let Some(path) = &args.client_cert_config {
        context.certificates =
            crate::network::certificates_from_file(path).map_err(|e| Failure(NOT_FOUND, e))?;
    }
    context.root = Some(collection.root.clone());
    context.collection_name = collection.name.clone();

    let mut environment = Environment::default();
    let mut secret_values = Vec::new();
    if let Some(name) = &args.env {
        let resolved = collection::resolve_environment(&collection.environments, name)
            .ok_or_else(|| Failure(NO_ENVIRONMENT, format!("no environment named {name}")))?;
        context.env_name = Some(name.clone());
        environment = resolved.environment;
        let external = collection
            .environments
            .iter()
            .find(|e| e.name == *name)
            .and_then(|e| e.external.clone());
        match (external, &args.secrets_env_file) {
            (Some(external), Some(file)) => {
                let file = std::path::absolute(file).unwrap_or_else(|_| file.clone());
                let file = if file.is_file() {
                    file
                } else {
                    return Err(Failure(
                        NOT_FOUND,
                        format!("secrets file not found: {}", file.display()),
                    ));
                };
                context.external = Some(Arc::new(Source::new(external, file)));
            }
            (Some(_), None) => eprintln!(
                "brusso: {name} takes secrets from a secret manager; \
                 pass --secrets-env-file to fetch them"
            ),
            _ => {}
        }
        // Secret values saved by the desktop application, parents first.
        let saved = store.secrets();
        for link in resolved.chain.iter().rev() {
            let values = saved.get(&collection.root).and_then(|c| c.get(link));
            for (name, value) in values.into_iter().flatten() {
                if environment
                    .secrets
                    .iter()
                    .any(|s| s.enabled && s.name == *name)
                {
                    replace(&mut context.secrets, name, value);
                }
            }
        }
    }
    if let Some(path) = &args.env_file {
        let file = environment_file(path)
            .map_err(|e| Failure(NO_ENVIRONMENT, format!("{}: {e}", path.display())))?;
        for variable in file.variables {
            environment.variables.retain(|v| v.name != variable.name);
            environment.variables.push(variable);
        }
        environment.secrets.extend(file.secrets);
    }
    for (name, value) in &args.env_vars {
        if environment.secrets.iter().any(|s| s.name == *name) {
            secret_values.push(value.clone());
        }
        context.secrets.retain(|(n, _)| n != name);
        environment.variables.retain(|v| v.name != *name);
        environment.variables.push(KeyValue {
            name: name.clone(),
            value: value.clone(),
            enabled: true,
            description: String::new(),
        });
    }
    context.environment = Some(environment);

    if let Some(name) = &args.global_env {
        let globals = store.globals();
        context.global = globals
            .iter()
            .find(|g| g.name == *name)
            .map(GlobalEnvironment::values)
            .ok_or_else(|| {
                Failure(
                    NO_GLOBAL_ENVIRONMENT,
                    format!("no global environment named {name}"),
                )
            })?;
    }
    for (name, value) in &args.global_env_vars {
        replace(&mut context.global, name, value);
    }

    Ok((context, secret_values))
}

fn line(progress: &Progress, masking: &ReportOptions) -> String {
    let outcome = &progress.outcome;
    let status = Status::of(progress);
    let mark = match status {
        Status::Pass => "✓",
        Status::Fail | Status::Error => "✕",
        Status::Skipped => "-",
    };
    let answer = match &outcome.response {
        Some(r) => format!("{} {}, {} ms", r.status, r.status_text, r.elapsed_ms()),
        None if outcome.skipped => "skipped".to_string(),
        None => "no response".to_string(),
    };
    let mut text = format!("{mark} {} ({answer})", progress.item.name);
    for message in outcome.error.iter().chain(&outcome.script_errors) {
        text.push_str(&format!("\n    {message}"));
    }
    for result in outcome.results() {
        let mark = if result.passed() { "✓" } else { "✕" };
        text.push_str(&format!("\n    {mark} {}", result.description));
        if let Some(error) = &result.error {
            text.push_str(&format!(": {error}"));
        }
    }
    masking.mask(&text)
}

fn print_summary(summary: Summary, iterations: usize) {
    let row = |name: &str, total: usize, passed: usize, failed: usize| {
        println!("{name:<11} {passed} passed, {failed} failed, {total} total");
    };
    println!();
    if iterations > 1 {
        println!("Iterations  {iterations}");
    }
    let requests = summary.requests;
    row("Requests", requests.total, requests.passed, requests.failed);
    if summary.skipped > 0 {
        println!("Skipped     {}", summary.skipped);
    }
    row(
        "Assertions",
        summary.assertions.total,
        summary.assertions.passed,
        summary.assertions.failed,
    );
    row(
        "Tests",
        summary.tests.total,
        summary.tests.passed,
        summary.tests.failed,
    );
}

fn execute(args: Args) -> Result<i32, Failure> {
    let here = match args.paths.first() {
        Some(first) => first
            .canonicalize()
            .map_err(|_| Failure(NOT_FOUND, format!("not found: {}", first.display())))?,
        None => std::env::current_dir().map_err(|e| Failure(OTHER, e.to_string()))?,
    };
    let root = collection_root(&here).ok_or_else(|| {
        Failure(
            NOT_IN_COLLECTION,
            "no bruno.json or opencollection.yml here or above".to_string(),
        )
    })?;
    let collection =
        Collection::open(&root).map_err(|e| Failure(OTHER, format!("cannot open: {e}")))?;

    // Checked before the run, so that a long run is not lost to a typo.
    let reports = [
        &args.reporter_json,
        &args.reporter_junit,
        &args.reporter_html,
    ];
    for path in reports.into_iter().flatten() {
        let folder = path.parent().filter(|p| !p.as_os_str().is_empty());
        if folder.is_some_and(|f| !f.is_dir()) {
            return Err(Failure(
                NO_OUTPUT_DIR,
                format!("the folder of {} does not exist", path.display()),
            ));
        }
    }

    let rows = match &args.data {
        Some(path) => data::load(path).map_err(|e| Failure(BAD_DATA, e))?,
        None => Vec::new(),
    };
    let items = select(&collection, &args.paths, args.recursive)?;
    let items = filtered(&collection.root, items, &args);
    if items.is_empty() {
        println!("No requests to run.");
    }
    let (context, secrets) = context(&collection, &Store::user(), &args)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .map_err(|e| Failure(OTHER, format!("cannot start the runtime: {e}")))?;
    // Fetched first, so that the output and reports can mask the values.
    for error in runtime.block_on(context.fetch_secrets()) {
        eprintln!("brusso: secret manager: {error}");
    }
    let mut masking = args.report.clone();
    masking.secrets = ReportOptions::for_context(&context).secrets;
    masking.secrets.extend(secrets);
    let options = RunOptions {
        delay: args.delay,
        bail: args.bail,
        iterations: args.iterations,
        data: rows,
    };
    let iterations = options.total_iterations();

    let mut results: Vec<Progress> = Vec::new();
    let cancel = AtomicBool::new(false);
    runtime.block_on(run_all(&context, &items, &options, &cancel, |progress| {
        let new_iteration = results
            .last()
            .is_none_or(|last| last.iteration != progress.iteration);
        if iterations > 1 && new_iteration {
            println!("\nIteration {}", progress.iteration + 1);
        }
        for log in &progress.outcome.logs {
            println!("    {}", masking.mask(&log.text));
        }
        println!("{}", line(&progress, &masking));
        results.push(progress);
    }));

    let summary = Summary::of(&results);
    print_summary(summary, iterations);

    let root = &collection.root;
    type Render = fn(&[Progress], &Path, &ReportOptions) -> String;
    let outputs: [(&Option<PathBuf>, Render); 3] = [
        (&args.reporter_json, report::json),
        (&args.reporter_junit, report::junit),
        (&args.reporter_html, report::html),
    ];
    for (path, render) in outputs {
        if let Some(path) = path {
            std::fs::write(path, render(&results, root, &masking))
                .map_err(|e| Failure(OTHER, format!("cannot write {}: {e}", path.display())))?;
            println!("Wrote {}", path.display());
        }
    }
    Ok(if summary.passed() { 0 } else { FAILED })
}

/// Runs with the arguments after `run` and gives the exit code.
pub fn run(args: Vec<String>) -> i32 {
    let result = parse(args).and_then(|args| {
        if args.help {
            print!("{USAGE}");
            return Ok(0);
        }
        execute(args)
    });
    result.unwrap_or_else(|Failure(code, message)| {
        eprintln!("brusso: {message}");
        code
    })
}

pub const DOCS_USAGE: &str = "\
Usage: brusso docs generate [options]

Writes the collection around the current folder as one HTML page.

  -o, --output FILE      where to write (default: the collection's name)
  --envs A,B             list these environments' variables
  --all-envs             list every environment
  --tags A,B             only requests with one of these tags
  --exclude-tags A,B     skip requests with one of these tags

Secret values are never written. Bodies, examples and documentation are
included as they are: read the page before sharing it.
";

/// Runs with the arguments after `docs` and gives the exit code.
pub fn docs(args: Vec<String>) -> i32 {
    generate_docs(args).unwrap_or_else(|Failure(code, message)| {
        eprintln!("brusso: {message}");
        code
    })
}

fn generate_docs(args: Vec<String>) -> Result<i32, Failure> {
    let mut args = args.into_iter();
    match args.next().as_deref() {
        Some("generate") => {}
        Some("-h" | "--help") => {
            print!("{DOCS_USAGE}");
            return Ok(0);
        }
        _ => return Err(Failure(OTHER, "use `brusso docs generate`".to_string())),
    }
    let mut options = DocsOptions::default();
    let mut output: Option<PathBuf> = None;
    let mut all_environments = false;
    while let Some(flag) = args.next() {
        let mut value = || {
            args.next()
                .ok_or_else(|| Failure(OTHER, format!("{flag} needs a value")))
        };
        let list = |text: String| -> Vec<String> {
            text.split(',')
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_string)
                .collect()
        };
        match flag.as_str() {
            "-o" | "--output" => output = Some(value()?.into()),
            "--envs" => options.environments = list(value()?),
            "--all-envs" => all_environments = true,
            "--tags" => options.tags = list(value()?),
            "--exclude-tags" => options.exclude_tags = list(value()?),
            "-h" | "--help" => {
                print!("{DOCS_USAGE}");
                return Ok(0);
            }
            other => return Err(Failure(OTHER, format!("unknown option {other}"))),
        }
    }
    let here = std::env::current_dir().map_err(|e| Failure(OTHER, e.to_string()))?;
    let root = collection_root(&here).ok_or_else(|| {
        Failure(
            NOT_IN_COLLECTION,
            "no bruno.json or opencollection.yml here or above".to_string(),
        )
    })?;
    let collection =
        Collection::open(&root).map_err(|e| Failure(OTHER, format!("cannot open: {e}")))?;
    if all_environments {
        options.environments = collection
            .environments
            .iter()
            .map(|e| e.name.clone())
            .collect();
    }
    if let Some(missing) = options
        .environments
        .iter()
        .find(|name| !collection.environments.iter().any(|e| &e.name == *name))
    {
        return Err(Failure(
            NO_ENVIRONMENT,
            format!("no environment named {missing}"),
        ));
    }
    let output = output.unwrap_or_else(|| crate::docs::file_name(&collection.name).into());
    std::fs::write(&output, crate::docs::html(&collection, &options))
        .map_err(|e| Failure(OTHER, format!("cannot write {}: {e}", output.display())))?;
    println!("Wrote {}", output.display());
    Ok(0)
}

pub const MOCK_USAGE: &str = "\
Usage: brusso mock [folder] [options]

Serves the response examples of a collection on this computer until stopped.

  --port N       port to listen on (default: 4000)
  --openapi FILE answer from an OpenAPI or Swagger file instead
  --delay MS     wait before every response

The x-mock-response-name or x-mock-response-code header picks one example.
";

/// Runs with the arguments after `mock` and gives the exit code.
pub fn mock(args: Vec<String>) -> i32 {
    serve_mock(args).unwrap_or_else(|Failure(code, message)| {
        eprintln!("brusso: {message}");
        code
    })
}

fn serve_mock(args: Vec<String>) -> Result<i32, Failure> {
    let mut args = args.into_iter();
    let (mut folder, mut port, mut delay) = (None, 4000u16, 0u64);
    let mut openapi: Option<PathBuf> = None;
    while let Some(arg) = args.next() {
        if arg == "--openapi" {
            let file = args
                .next()
                .ok_or_else(|| Failure(OTHER, "--openapi needs a file".to_string()))?;
            openapi = Some(file.into());
            continue;
        }
        let mut number = || {
            args.next()
                .and_then(|v| v.parse::<u64>().ok())
                .ok_or_else(|| Failure(OTHER, format!("{arg} needs a number")))
        };
        match arg.as_str() {
            "-h" | "--help" => {
                print!("{MOCK_USAGE}");
                return Ok(0);
            }
            "--port" => {
                port = u16::try_from(number()?)
                    .map_err(|_| Failure(OTHER, "a port is at most 65535".to_string()))?
            }
            "--delay" => delay = number()?,
            flag if flag.starts_with('-') => {
                return Err(Failure(OTHER, format!("unknown option {flag}")))
            }
            path => folder = Some(PathBuf::from(path)),
        }
    }
    let routes = match openapi {
        Some(file) => crate::port::openapi_routes(&file)
            .map_err(|e| Failure(NOT_FOUND, format!("{}: {e}", file.display())))?,
        None => {
            let start = match folder {
                Some(folder) => folder,
                None => std::env::current_dir().map_err(|e| Failure(OTHER, e.to_string()))?,
            };
            let start = start
                .canonicalize()
                .map_err(|e| Failure(NOT_FOUND, format!("{}: {e}", start.display())))?;
            let root = collection_root(&start).ok_or_else(|| {
                Failure(
                    NOT_IN_COLLECTION,
                    "no bruno.json or opencollection.yml here or above".to_string(),
                )
            })?;
            let collection =
                Collection::open(&root).map_err(|e| Failure(OTHER, format!("cannot open: {e}")))?;
            let (routes, problems) = crate::mock::routes(&collection);
            for problem in problems {
                eprintln!("brusso: {problem}");
            }
            if routes.is_empty() {
                return Err(Failure(
                    NOT_FOUND,
                    "no request of this collection has a saved response example".to_string(),
                ));
            }
            routes
        }
    };
    for route in &routes {
        println!(
            "{} {}  {} ({})",
            route.method, route.path, route.example.name, route.example.status
        );
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .map_err(|e| Failure(OTHER, format!("cannot start the runtime: {e}")))?;
    runtime.block_on(async {
        let log = |entry: &crate::mock::Entry| {
            println!(
                "{} {} -> {} {}",
                entry.method,
                entry.path,
                entry.status,
                entry.route.as_deref().unwrap_or("no match")
            );
        };
        let server = crate::mock::Mock::start(
            port,
            routes,
            Duration::from_millis(delay),
            Some(Box::new(log)),
        )
        .await
        .map_err(|e| Failure(OTHER, e))?;
        println!("Mock server on {} (Ctrl+C stops it)", server.url());
        std::future::pending::<Result<i32, Failure>>().await
    })
}
