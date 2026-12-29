//! Everything runs against a one-shot server on 127.0.0.1.

use std::time::Duration;

use brusso_bru::{parse, Environment};
use brusso_http::{
    interpolate, prepare, variables, Client, HttpError, PrepareError, Request, Variables,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Answers one connection with `response`. Returns the base URL and the bytes
/// the client sent.
async fn serve(response: Vec<u8>, delay: Duration) -> (String, tokio::task::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        let mut buffer = [0; 1024];
        while !is_complete(&request) {
            let read = stream.read(&mut buffer).await.unwrap();
            if read == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..read]);
        }
        tokio::time::sleep(delay).await;
        let _ = stream.write_all(&response).await;
        let _ = stream.shutdown().await;
        String::from_utf8_lossy(&request).into_owned()
    });
    (base, handle)
}

fn is_complete(request: &[u8]) -> bool {
    let text = String::from_utf8_lossy(request);
    let Some((head, body)) = text.split_once("\r\n\r\n") else {
        return false;
    };
    let length = head
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse::<usize>().ok())
        .unwrap_or(0);
    body.len() >= length
}

fn reply(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    let mut out = format!(
        "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n{headers}\r\n",
        body.len()
    )
    .into_bytes();
    out.extend_from_slice(body);
    out
}

fn client() -> Client {
    Client::builder().no_proxy().build().unwrap()
}

fn vars(pairs: &[(&str, &str)]) -> Variables {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn interpolates_nested_values_and_reports_unknown_names() {
    let vars = vars(&[("host", "example.com"), ("base", "https://{{ host }}")]);
    let result = interpolate("{{base}}/{{nope}}?x={{host}}", &vars);
    assert_eq!(result.text, "https://example.com/{{nope}}?x=example.com");
    assert_eq!(result.unresolved.into_iter().collect::<Vec<_>>(), ["nope"]);
    assert_eq!(
        interpolate("{{a {{host}} }}", &vars).text,
        "{{a example.com }}"
    );
    assert_eq!(interpolate("open {{host", &vars).text, "open {{host");
}

#[test]
fn self_referencing_variables_terminate() {
    let loops = vars(&[("a", "{{b}}"), ("b", "{{a}}")]);
    assert_eq!(interpolate("{{a}}", &loops).text, "{{a}}");

    let mut bomb = vars(&[("v9", "xxxxxxxxxxxxxxxx")]);
    for i in 1..9 {
        bomb.insert(format!("v{i}"), format!("{{{{v{}}}}}", i + 1).repeat(10));
    }
    assert!(interpolate("{{v1}}", &bomb).text.len() < 3 << 20);

    // The same shape, expanding to nothing.
    bomb.insert("v9".into(), String::new());
    let started = std::time::Instant::now();
    interpolate("{{v1}}", &bomb);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn request_vars_override_the_environment() {
    let env = Environment::from(&parse("vars {\n  a: env\n  b: env\n  ~c: off\n}\n").unwrap());
    let doc = parse("vars:pre-request {\n  b: request\n  ~a: off\n}\n").unwrap();
    assert_eq!(
        variables(&doc, Some(&env)),
        vars(&[("a", "env"), ("b", "request")])
    );
}

#[test]
fn prepares_url_headers_body_and_auth() {
    let doc = parse(concat!(
        "post {\n  url: {{host}}/users/:id/files/:name\n  body: json\n  auth: bearer\n}\n\n",
        "params:query {\n  q: {{term}}\n  ~off: 1\n}\n\n",
        "params:path {\n  id: 7\n  name: a/b c?%\n}\n\n",
        "headers {\n  x-trace: {{term}}\n  ~x-off: 1\n  Authorization: replaced\n}\n\n",
        "auth:bearer {\n  token: {{token}}\n}\n\n",
        "body:json {\n  {\"name\": \"{{term}}\"}\n}\n",
    ))
    .unwrap();
    let prepared = prepare(
        &doc,
        &vars(&[("host", "example.com"), ("term", "a b"), ("token", "t0k")]),
    )
    .unwrap();

    assert_eq!(prepared.request.method, "POST");
    assert_eq!(
        prepared.request.url,
        "http://example.com/users/7/files/a%2Fb%20c%3F%25?q=a+b"
    );
    let headers: Vec<(&str, &str)> = prepared
        .request
        .headers
        .iter()
        .map(|(n, v)| (n.as_str(), v.as_str()))
        .collect();
    assert_eq!(
        headers,
        [
            ("x-trace", "a b"),
            ("content-type", "application/json"),
            ("authorization", "Bearer t0k"),
        ]
    );
    assert_eq!(prepared.request.body.unwrap(), b"{\"name\": \"a b\"}");
    assert!(prepared.unresolved.is_empty() && prepared.warnings.is_empty());
}

#[test]
fn does_not_repeat_query_params_already_in_the_url() {
    let doc = parse("get {\n  url: http://a/p?x=1\n}\n\nparams:query {\n  x: 1\n}\n").unwrap();
    let prepared = prepare(&doc, &Variables::new()).unwrap();
    assert_eq!(prepared.request.url, "http://a/p?x=1");
}

#[test]
fn prepares_basic_and_api_key_auth() {
    let basic = parse(
        "get {\n  url: http://a\n  auth: basic\n}\n\nauth:basic {\n  username: user\n  password: pass\n}\n",
    )
    .unwrap();
    let prepared = prepare(&basic, &Variables::new()).unwrap();
    assert_eq!(
        prepared.request.headers,
        [(
            "authorization".to_string(),
            "Basic dXNlcjpwYXNz".to_string()
        )]
    );

    let api_key = parse(
        "get {\n  url: http://a\n  auth: apikey\n}\n\nauth:apikey {\n  key: api_key\n  value: k\n  placement: queryparams\n}\n",
    )
    .unwrap();
    let prepared = prepare(&api_key, &Variables::new()).unwrap();
    assert_eq!(prepared.request.url, "http://a/?api_key=k");
}

#[test]
fn says_what_it_cannot_do() {
    let prepare_source = |source: &str| prepare(&parse(source).unwrap(), &Variables::new());
    assert_eq!(
        prepare_source("meta {\n  name: folder\n}\n"),
        Err(PrepareError::NotARequest)
    );
    assert_eq!(
        prepare_source("get {\n  url: \n}\n"),
        Err(PrepareError::MissingUrl)
    );
    assert_eq!(
        prepare_source("post {\n  url: http://a\n  body: multipartForm\n}\n"),
        Err(PrepareError::UnsupportedBody("multipartForm".into()))
    );
    assert_eq!(
        prepare_source("get {\n  url: http://a\n  auth: oauth2\n}\n"),
        Err(PrepareError::UnsupportedAuth("oauth2".into()))
    );
    assert!(matches!(
        prepare_source("get {\n  url: ftp://a\n}\n"),
        Err(PrepareError::Url { .. })
    ));
    let inherit = prepare_source("get {\n  url: http://a\n  auth: inherit\n}\n").unwrap();
    assert_eq!(inherit.warnings.len(), 1);
}

#[tokio::test]
async fn sends_a_bru_request_and_measures_the_response() {
    let body = "{\"ok\":true,\"ном\":\"Али\"}".as_bytes();
    let (base, server) = serve(
        reply(
            "201 Created",
            "content-type: application/json\r\nset-cookie: a=1\r\nset-cookie: b=2\r\n",
            body,
        ),
        Duration::from_millis(30),
    )
    .await;
    let doc = parse(
        "post {\n  url: {{base}}/users\n  body: text\n}\n\nheaders {\n  x-id: 5\n}\n\nbody:text {\n  hello {{who}}\n}\n",
    )
    .unwrap();
    let prepared = prepare(&doc, &vars(&[("base", &base), ("who", "world")])).unwrap();

    let response = client().send(&prepared.request).await.unwrap();

    assert_eq!(
        (response.status, response.status_text.as_str()),
        (201, "Created")
    );
    assert_eq!(response.header("Content-Type"), Some("application/json"));
    assert_eq!(
        response
            .headers
            .iter()
            .filter(|(n, _)| n == "set-cookie")
            .count(),
        2
    );
    assert_eq!(response.body, body);
    assert_eq!(response.size(), body.len());
    assert!(response.elapsed_ms() >= 30);

    let sent = server.await.unwrap();
    assert!(sent.starts_with("POST /users HTTP/1.1\r\n"), "{sent}");
    assert!(sent.contains("\r\nx-id: 5\r\n"), "{sent}");
    assert!(sent.contains("\r\ncontent-type: text/plain\r\n"), "{sent}");
    assert!(sent.contains("\r\nuser-agent: brusso/0.1.0\r\n"), "{sent}");
    assert!(sent.ends_with("\r\n\r\nhello world"), "{sent}");
}

#[tokio::test]
async fn decodes_compressed_bodies() {
    // gzip of "hello hello hello"
    let gzip: &[u8] = &[
        31, 139, 8, 0, 0, 0, 0, 0, 2, 255, 203, 72, 205, 201, 201, 87, 200, 64, 144, 0, 128, 136,
        249, 229, 17, 0, 0, 0,
    ];
    let (base, _server) = serve(
        reply("200 OK", "content-encoding: gzip\r\n", gzip),
        Duration::ZERO,
    )
    .await;
    let request = Request {
        method: "GET".into(),
        url: base,
        ..Request::default()
    };
    let response = client().send(&request).await.unwrap();
    assert_eq!(response.text(), "hello hello hello");
    assert_eq!(response.size(), 17);
}

#[tokio::test]
async fn reports_timeouts_refused_connections_and_bad_input() {
    let (base, server) = serve(reply("200 OK", "", b""), Duration::from_secs(5)).await;
    let impatient = Client::builder()
        .no_proxy()
        .timeout(Duration::from_millis(50))
        .build()
        .unwrap();
    let mut request = Request {
        method: "GET".into(),
        url: base,
        ..Request::default()
    };
    let error = impatient.send(&request).await.unwrap_err();
    assert!(
        matches!(&error, HttpError::Transport(e) if e.is_timeout()),
        "{error}"
    );
    server.abort();

    // Bind, then drop, to get a port nothing listens on.
    let free = TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap();
    request.url = format!("http://{free}");
    let error = client().send(&request).await.unwrap_err();
    assert!(
        matches!(&error, HttpError::Transport(e) if e.is_connect()),
        "{error}"
    );

    request.headers = vec![("bad name".into(), "x".into())];
    assert!(matches!(
        client().send(&request).await,
        Err(HttpError::Header(_))
    ));
    request.headers.clear();
    request.method = "NOT VALID".into();
    assert!(matches!(
        client().send(&request).await,
        Err(HttpError::Method(_))
    ));
}
