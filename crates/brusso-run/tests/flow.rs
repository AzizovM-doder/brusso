use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use brusso_http::Client;
use brusso_run::collection::{read_document, Collection};
use brusso_run::{edit, requests_in, run_all, Context, Outcome, RunOptions};

#[derive(Debug, Clone)]
struct Seen {
    connection: usize,
    line: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Seen {
    fn header(&self, name: &str) -> &str {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map_or("", |(_, v)| v)
    }
}

type Log = Arc<Mutex<Vec<Seen>>>;

fn reply(status: &str, headers: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\n{headers}content-length: {}\r\n\r\n{body}",
        body.len()
    )
}

fn route(seen: &Seen) -> String {
    let path = seen.line.split(' ').nth(1).unwrap_or_default();
    let json = "content-type: application/json\r\n";
    let auth = seen.header("authorization");
    match path.split('?').next().unwrap_or_default() {
        "/redirect" => reply("302 Found", "location: /echo\r\n", ""),
        "/see-other" => reply("303 See Other", "location: /echo\r\n", ""),
        "/loop" => reply("302 Found", "location: /loop\r\n", ""),
        "/cookie" => reply("200 OK", "set-cookie: sid=42; Path=/\r\n", ""),
        "/digest" => {
            if auth.starts_with("Digest username=\"u\"") {
                reply("200 OK", "", "in")
            } else {
                reply(
                    "401 Unauthorized",
                    "www-authenticate: Digest realm=\"r\", nonce=\"n\", qop=\"auth\"\r\n",
                    "",
                )
            }
        }
        "/ntlm" => {
            // Type 2 with an empty target name and no target information.
            let challenge =
                "TlRMTVNTUAACAAAAAAAAADAAAAAFgggAASNFZ4mrze8AAAAAAAAAAAQABAAwAAAAAAAAAA==";
            if auth.starts_with("NTLM TlRMTVNTUAAB") {
                reply(
                    "401 Unauthorized",
                    &format!("www-authenticate: NTLM {challenge}\r\n"),
                    "",
                )
            } else if auth.starts_with("NTLM TlRMTVNTUAAD") {
                reply("200 OK", "", "in")
            } else {
                reply("401 Unauthorized", "", "")
            }
        }
        "/token" => reply(
            "200 OK",
            json,
            "{\"access_token\":\"tok-1\",\"expires_in\":3600}",
        ),
        "/missing" => reply("404 Not Found", json, "{}"),
        _ => reply("200 OK", json, "{\"id\":7,\"name\":\"Ali\"}"),
    }
}

/// A server that keeps connections open and remembers what it was asked.
fn serve() -> (String, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let log: Log = Arc::default();
    let shared = log.clone();
    let connections = Arc::new(AtomicUsize::new(0));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { break };
            let log = shared.clone();
            let connection = connections.fetch_add(1, Ordering::SeqCst);
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut stream = stream;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    let mut headers = Vec::new();
                    loop {
                        let mut header = String::new();
                        reader.read_line(&mut header).unwrap();
                        let Some((name, value)) = header.trim_end().split_once(':') else {
                            break;
                        };
                        headers.push((name.to_string(), value.trim().to_string()));
                    }
                    let length = headers
                        .iter()
                        .find(|(n, _)| n.eq_ignore_ascii_case("content-length"))
                        .and_then(|(_, v)| v.parse().ok())
                        .unwrap_or(0);
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    let seen = Seen {
                        connection,
                        line: line.trim_end().to_string(),
                        headers,
                        body: String::from_utf8_lossy(&body).into_owned(),
                    };
                    let answer = route(&seen);
                    log.lock().unwrap().push(seen);
                    if stream.write_all(answer.as_bytes()).is_err() {
                        break;
                    }
                }
            });
        }
    });
    (address, log)
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("brusso-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Folder(path.canonicalize().unwrap())
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn context(root: &Path) -> Context {
    let mut context = Context::new(Client::builder().no_proxy().build().unwrap());
    context.root = Some(root.to_path_buf());
    context
}

async fn run(context: &Context, path: &Path) -> Outcome {
    context.execute(path, &read_document(path).unwrap()).await
}

#[tokio::test(flavor = "multi_thread")]
async fn inherited_settings_scripts_assertions_and_tests() {
    let (server, log) = serve();
    let folder = Folder::new("inherit");
    folder.file("bruno.json", "{\"name\": \"demo\"}");
    folder.file(".env", "SECRET=\"from-env\"\n");
    folder.file(
        "collection.bru",
        "headers {\n  x-collection: yes\n  x-shared: collection\n}\n\n\
         auth {\n  mode: bearer\n}\n\nauth:bearer {\n  token: {{token}}\n}\n\n\
         vars:pre-request {\n  base: http://nowhere\n}\n\n\
         script:pre-request {\n  bru.setVar(\"order\", \"c\");\n}\n\n\
         script:post-response {\n  bru.setVar(\"after\", bru.getVar(\"after\") + \"c\");\n}\n\n\
         tests {\n  test(\"collection test\", () => expect(res.status).to.equal(200));\n}\n",
    );
    folder.file(
        "users/folder.bru",
        "meta {\n  name: users\n}\n\nheaders {\n  x-shared: folder\n}\n\n\
         script:pre-request {\n  bru.setVar(\"order\", bru.getVar(\"order\") + \"f\");\n}\n\n\
         script:post-response {\n  bru.setVar(\"after\", bru.getVar(\"after\") + \"f\");\n}\n",
    );
    let request = folder.file(
        "users/get.bru",
        "meta {\n  name: get\n}\n\n\
         get {\n  url: {{base}}/echo\n  body: none\n  auth: inherit\n}\n\n\
         headers {\n  x-env: {{process.env.SECRET}}\n}\n\n\
         script:pre-request {\n  bru.setVar(\"order\", bru.getVar(\"order\") + \"r\");\n  \
         req.setHeader(\"x-order\", bru.getVar(\"order\"));\n  bru.setEnvVar(\"token\", \"t-9\");\n}\n\n\
         vars:post-response {\n  userId: res.body.id\n}\n\n\
         script:post-response {\n  bru.setVar(\"after\", \"r\");\n}\n\n\
         assert {\n  res.status: eq 200\n  res.body.name: eq Vali\n}\n\n\
         tests {\n  test(\"request test\", () => expect(bru.getVar(\"userId\")).to.equal(7));\n}\n",
    );
    let mut context = context(&folder.0);
    context.environment = Some(brusso_bru::Environment::from(
        &brusso_bru::parse(&format!("vars {{\n  base: {server}\n}}\n")).unwrap(),
    ));
    context.env_name = Some("local".into());

    let outcome = run(&context, &request).await;
    assert_eq!(outcome.error, None, "{outcome:?}");
    assert!(
        outcome.script_errors.is_empty(),
        "{:?}",
        outcome.script_errors
    );
    let seen = log.lock().unwrap()[0].clone();
    assert_eq!(seen.header("x-collection"), "yes");
    assert_eq!(seen.header("x-shared"), "folder");
    assert_eq!(seen.header("x-env"), "from-env");
    assert_eq!(seen.header("x-order"), "cfr");
    assert_eq!(seen.header("authorization"), "Bearer t-9");
    let runtime = context.state.runtime_vars();
    // Sandwich flow: request, folder, collection after the response.
    assert_eq!(runtime["after"], "rfc");
    let names: Vec<_> = outcome
        .tests
        .iter()
        .map(|t| (t.description.as_str(), t.passed()))
        .collect();
    assert_eq!(names, [("request test", true), ("collection test", true)]);
    assert!(outcome.assertions[0].passed() && !outcome.assertions[1].passed());
    assert!(!outcome.passed());
}

#[tokio::test(flavor = "multi_thread")]
async fn bodies_and_authentication() {
    let (server, log) = serve();
    let folder = Folder::new("bodies");
    let context = context(&folder.0);
    let send = |name: &str, text: String| folder.file(name, &text);
    let last = |log: &Log| log.lock().unwrap().last().unwrap().clone();

    let form = send(
        "form.bru",
        format!(
            "post {{\n  url: {server}/echo\n  body: formUrlEncoded\n}}\n\n\
             body:form-urlencoded {{\n  a: 1 2\n  ~b: off\n  c: x&y\n}}\n"
        ),
    );
    assert_eq!(run(&context, &form).await.error, None);
    assert_eq!(last(&log).body, "a=1+2&c=x%26y");
    assert_eq!(
        last(&log).header("content-type"),
        "application/x-www-form-urlencoded"
    );

    let graphql = send(
        "graphql.bru",
        format!(
            "post {{\n  url: {server}/echo\n  body: graphql\n}}\n\n\
             body:graphql {{\n  query {{ me }}\n}}\n\nbody:graphql:vars {{\n  {{\n    // c\n    \"n\": 1\n  }}\n}}\n"
        ),
    );
    assert_eq!(run(&context, &graphql).await.error, None);
    assert_eq!(
        last(&log).body,
        "{\"query\":\"query { me }\",\"variables\":{\"n\":1}}"
    );

    folder.file("data.bin", "raw-bytes");
    let file = send(
        "file.bru",
        format!(
            "post {{\n  url: {server}/echo\n  body: file\n}}\n\n\
             body:file {{\n  file: @file(data.bin) @contentType(text/csv)\n}}\n"
        ),
    );
    assert_eq!(run(&context, &file).await.error, None);
    assert_eq!(last(&log).body, "raw-bytes");
    assert_eq!(last(&log).header("content-type"), "text/csv");

    let digest = send(
        "digest.bru",
        format!(
            "get {{\n  url: {server}/digest\n  auth: digest\n}}\n\n\
             auth:digest {{\n  username: u\n  password: p\n}}\n"
        ),
    );
    assert_eq!(run(&context, &digest).await.response.unwrap().status, 200);

    let ntlm = send(
        "ntlm.bru",
        format!(
            "post {{\n  url: {server}/ntlm\n  body: text\n  auth: ntlm\n}}\n\n\
             body:text {{\n  payload\n}}\n\n\
             auth:ntlm {{\n  username: u\n  password: p\n  domain: d\n}}\n"
        ),
    );
    let outcome = run(&context, &ntlm).await;
    assert_eq!(outcome.error, None);
    assert_eq!(outcome.response.unwrap().status, 200);
    {
        let log = log.lock().unwrap();
        let [first, second] = &log[log.len() - 2..] else {
            panic!()
        };
        assert_eq!(
            first.connection, second.connection,
            "NTLM needs one connection"
        );
        assert_eq!((first.body.as_str(), second.body.as_str()), ("", "payload"));
    }

    let oauth = send(
        "oauth.bru",
        format!(
            "get {{\n  url: {server}/echo\n  auth: oauth2\n}}\n\n\
             auth:oauth2 {{\n  grant_type: client_credentials\n  access_token_url: {server}/token\n  \
             client_id: id\n  client_secret: s\n  credentials_placement: basic_auth_header\n}}\n"
        ),
    );
    assert_eq!(run(&context, &oauth).await.error, None);
    assert_eq!(last(&log).header("authorization"), "Bearer tok-1");
    let before = log.lock().unwrap().len();
    assert_eq!(run(&context, &oauth).await.error, None);
    assert_eq!(log.lock().unwrap().len(), before + 1, "the token is cached");
}

#[tokio::test(flavor = "multi_thread")]
async fn redirects_cookies_and_settings() {
    let (server, log) = serve();
    let folder = Folder::new("redirects");
    let context = context(&folder.0);
    let get = |name: &str, path: &str, extra: &str| {
        folder.file(
            name,
            &format!("post {{\n  url: {server}{path}\n  body: text\n}}\n\nbody:text {{\n  b\n}}\n{extra}"),
        )
    };

    let outcome = run(&context, &get("r.bru", "/redirect", "")).await;
    let response = outcome.response.unwrap();
    assert_eq!((response.status, response.redirects.len()), (200, 1));
    assert!(log
        .lock()
        .unwrap()
        .last()
        .unwrap()
        .line
        .starts_with("GET /echo"));

    let off = get(
        "off.bru",
        "/redirect",
        "\nsettings {\n  followRedirects: false\n}\n",
    );
    assert_eq!(run(&context, &off).await.response.unwrap().status, 302);

    let outcome = run(&context, &get("loop.bru", "/loop", "")).await;
    assert!(outcome.error.unwrap().contains("redirects"));

    run(&context, &get("cookie.bru", "/cookie", "")).await;
    run(&context, &get("after.bru", "/echo", "")).await;
    assert_eq!(
        log.lock().unwrap().last().unwrap().header("cookie"),
        "sid=42"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_runner_follows_the_script_and_stops_on_bail() {
    let (server, _log) = serve();
    let folder = Folder::new("runner");
    let request = |name: &str, seq: u32, path: &str, extra: &str| {
        folder.file(
            &format!("{name}.bru"),
            &format!(
                "meta {{\n  name: {name}\n  seq: {seq}\n}}\n\nget {{\n  url: {server}{path}\n}}\n\n\
                 assert {{\n  res.status: eq 200\n}}\n{extra}"
            ),
        );
    };
    request(
        "a",
        1,
        "/echo",
        "\nscript:post-response {\n  bru.setNextRequest(\"c\");\n}\n",
    );
    request("b", 2, "/echo", "");
    request("c", 3, "/missing", "");
    request(
        "d",
        4,
        "/echo",
        "\nscript:pre-request {\n  bru.runner.skipRequest();\n}\n",
    );
    let collection = Collection::open(&folder.0).unwrap();
    let items = requests_in(&collection.items, None);
    let context = context(&folder.0);

    let go = |bail| {
        let context = context.clone();
        let items = items.clone();
        async move {
            let mut seen = Vec::new();
            let options = RunOptions {
                bail,
                ..RunOptions::default()
            };
            run_all(&context, &items, &options, &AtomicBool::new(false), |p| {
                seen.push((p.item.name, p.outcome.passed(), p.outcome.skipped))
            })
            .await;
            seen
        }
    };
    let owned = |name: &str, passed, skipped| (name.to_string(), passed, skipped);
    assert_eq!(
        go(false).await,
        [
            owned("a", true, false),
            owned("c", false, false),
            owned("d", true, true)
        ]
    );
    assert_eq!(go(true).await.len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn run_request_and_send_request_from_a_script() {
    let (server, log) = serve();
    let folder = Folder::new("nested");
    folder.file(
        "auth/login.bru",
        &format!("get {{\n  url: {server}/echo?login=1\n}}\n"),
    );
    let main = folder.file(
        "main.bru",
        &format!(
            "get {{\n  url: {server}/echo\n}}\n\nscript:pre-request {{\n  \
             const a = await bru.runRequest(\"auth/login\");\n  \
             const b = await bru.sendRequest(\"{server}/echo?extra=1\");\n  \
             req.setHeader(\"x-got\", a.data.name + b.data.id);\n}}\n"
        ),
    );
    let outcome = run(&context(&folder.0), &main).await;
    assert_eq!(outcome.error, None, "{:?}", outcome.script_errors);
    let log = log.lock().unwrap();
    assert_eq!(log.len(), 3);
    assert_eq!(log[2].header("x-got"), "Ali7");
}

#[test]
fn files_are_created_renamed_copied_and_deleted() {
    let folder = Folder::new("edit-yml");
    let root = edit::new_collection(&folder.0, "My API").unwrap();
    assert!(root.join("opencollection.yml").is_file());
    edit_files(&folder, &root, "yml");
    let text = std::fs::read_to_string(root.join("environments/dev.yml")).unwrap();
    assert_eq!(
        text,
        "name: dev\nvariables:\n  - name: a\n    value: \"2\"\n  - secret: true\n    name: key\n"
    );
}

#[test]
fn files_of_a_bru_collection_stay_bru() {
    let folder = Folder::new("edit-bru");
    folder.file(
        "My API/bruno.json",
        "{\"version\": \"1\", \"name\": \"My API\", \"type\": \"collection\"}",
    );
    let root = folder.0.join("My API");
    edit_files(&folder, &root, "bru");
    let text = std::fs::read_to_string(root.join("environments/dev.bru")).unwrap();
    assert_eq!(text, "vars {\n  a: 2\n}\n\nvars:secret [\n  key\n]\n");
}

fn edit_files(folder: &Folder, root: &std::path::Path, extension: &str) {
    let users = edit::new_folder(root, "Users").unwrap();
    let request = edit::new_request(&users, "Get: all").unwrap();
    assert!(request.ends_with(format!("Users/Get- all.{extension}")));
    assert!(edit::new_request(&users, "Get: all").is_err());
    assert!(edit::new_request(&users, "folder").is_err());
    assert!(edit::new_request(&users, "..").is_err());
    let renamed = edit::rename(&request, "List").unwrap();
    let copy = edit::duplicate(&renamed).unwrap();
    let document = read_document(&copy).unwrap();
    assert_eq!(document.name(), Some("List copy"));
    assert_eq!(document.get("meta", "seq"), Some("2"));
    let users = edit::rename(&users, "People").unwrap();

    let spec = brusso_run::curl::parse(
        "curl -X POST https://x.test/a?b=1 -u me:pass -H 'X-A: yes' -F name=Ali -F file=@a.png",
    )
    .unwrap();
    let imported = edit::new_request_from(root, "Imported", &spec, false).unwrap();
    let document = read_document(&imported).unwrap();
    assert_eq!(document.method().as_deref(), Some("POST"));
    assert_eq!(document.body_mode(), "multipartForm");
    assert_eq!(document.multipart_fields().len(), 2);
    assert_eq!(document.auth_mode(), "basic");
    assert_eq!(document.get("auth:basic", "password"), Some("pass"));
    let spec =
        brusso_run::curl::parse("curl https://x.test/graphql -d '{\"query\":\"{a}\"}'").unwrap();
    edit::new_request_from(root, "Graph", &spec, true).unwrap();

    let settings = edit::settings_file(&users, false).unwrap();
    assert!(settings.ends_with(format!("folder.{extension}")));
    assert!(edit::settings_file(root, true).unwrap().is_file());

    let collection = Collection::open(root).unwrap();
    assert_eq!(collection.name, "My API");
    assert_eq!(requests_in(&collection.items, None).len(), 4);

    let variable = |name: &str, value: &str| brusso_bru::KeyValue {
        name: name.into(),
        value: value.into(),
        enabled: true,
        description: String::new(),
    };
    edit::save_environment(root, "dev", &[variable("a", "1")], &[variable("key", "")]).unwrap();
    edit::save_environment(root, "dev", &[variable("a", "2")], &[variable("key", "")]).unwrap();
    let collection = Collection::open(root).unwrap();
    assert_eq!(collection.environments.len(), 1);
    assert_eq!(
        collection.environments[0].environment.variables[0].value,
        "2"
    );
    assert_eq!(
        collection.environments[0].environment.secrets[0].name,
        "key"
    );

    assert!(edit::delete(root, root).is_err());
    assert!(edit::delete(root, &folder.0).is_err());
    edit::delete(root, &users).unwrap();
    assert!(!users.exists());
}

/// Settings of the collection and of folders reach a YAML request, and a
/// script can run another request of the collection.
#[tokio::test(flavor = "multi_thread")]
async fn a_yaml_collection_runs_with_inherited_settings() {
    let (server, log) = serve();
    let folder = Folder::new("yml-run");
    folder.file(
        "opencollection.yml",
        &format!(
            "opencollection: 1.0.0\ninfo:\n  name: y\nrequest:\n  headers:\n    - name: x-root\n      value: r\n  auth:\n    type: bearer\n    token: \"{{{{t}}}}\"\n  variables:\n    - name: t\n      value: abc\n    - name: host\n      value: {server}\n"
        ),
    );
    folder.file(
        "api/folder.yml",
        "info:\n  name: api\n  type: folder\nrequest:\n  headers:\n    - name: x-folder\n      value: f\n",
    );
    folder.file(
        "api/login.yml",
        "info:\n  name: login\n  type: http\nhttp:\n  method: GET\n  url: \"{{host}}/echo?login=1\"\n",
    );
    let main = folder.file(
        "api/main.yml",
        "info:\n  name: main\n  type: http\nhttp:\n  method: GET\n  url: \"{{host}}/echo\"\n  auth: inherit\nruntime:\n  scripts:\n    - type: before-request\n      code: |-\n        const a = await bru.runRequest(\"api/login\");\n        req.setHeader(\"x-got\", a.data.name);\n",
    );
    let outcome = run(&context(&folder.0), &main).await;
    assert_eq!(outcome.error, None, "{:?}", outcome.script_errors);
    let log = log.lock().unwrap();
    assert_eq!(log.len(), 2);
    let sent = &log[1];
    assert_eq!(sent.header("x-root"), "r");
    assert_eq!(sent.header("x-folder"), "f");
    assert_eq!(sent.header("authorization"), "Bearer abc");
    assert_eq!(sent.header("x-got"), "Ali");
}
