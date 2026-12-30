//! `curl` commands turned into requests.

use brusso_run::curl::{is_curl, parse, Body};

#[test]
fn plain_get() {
    let curl = parse("curl https://example.com/users?limit=3").unwrap();
    assert_eq!(curl.method, "GET");
    assert_eq!(curl.url, "https://example.com/users?limit=3");
    assert_eq!(curl.body, Body::None);
    assert!(curl.ignored.is_empty());
}

#[test]
fn copied_from_a_browser() {
    let curl = parse(
        "curl 'https://api.example.com/v1/items' \\\n  -H 'accept: application/json' \\\n  -H 'content-type: application/json' \\\n  --data-raw $'{\"name\":\"a\\'b\",\"n\":1}' \\\n  --compressed",
    )
    .unwrap();
    assert_eq!(curl.method, "POST");
    assert_eq!(curl.headers.len(), 2);
    assert_eq!(curl.body, Body::Json("{\"name\":\"a'b\",\"n\":1}".into()));
    assert!(curl.ignored.is_empty());
}

#[test]
fn form_fields_are_decoded_and_the_implied_header_dropped() {
    let curl = parse(
        "curl -XPUT -H \"Content-Type: application/x-www-form-urlencoded\" -d 'a=1%202&b=x+y' --data-urlencode 'c=&d' http://h/",
    )
    .unwrap();
    assert_eq!(curl.method, "PUT");
    assert!(curl.headers.is_empty());
    let Body::Form(rows) = curl.body else {
        panic!("not a form")
    };
    let pairs: Vec<_> = rows
        .iter()
        .map(|r| (r.name.as_str(), r.value.as_str()))
        .collect();
    assert_eq!(pairs, [("a", "1 2"), ("b", "x y"), ("c", "&d")]);
}

#[test]
fn data_that_is_not_a_form_stays_as_text() {
    let curl = parse("curl -d 'hello' http://h/").unwrap();
    assert_eq!(curl.body, Body::Text("hello".into()));
    assert_eq!(
        curl.headers,
        [(
            "Content-Type".into(),
            "application/x-www-form-urlencoded".into()
        )]
    );
}

#[test]
fn get_moves_data_into_the_query() {
    let curl = parse("curl -sSLG http://h/s -d q=1 -d r=2").unwrap();
    assert_eq!(curl.method, "GET");
    assert_eq!(curl.url, "http://h/s?q=1&r=2");
    assert_eq!(curl.body, Body::None);
}

#[test]
fn files_auth_and_cookies() {
    let curl = parse(
        "curl -u ali:s3cret -b 'sid=1' -F 'avatar=@me.png;type=image/png' -F 'name=Ali' http://h/up",
    )
    .unwrap();
    assert_eq!(curl.method, "POST");
    assert_eq!(curl.basic, Some(("ali".into(), "s3cret".into())));
    assert_eq!(curl.headers, [("Cookie".into(), "sid=1".into())]);
    let Body::Multipart(parts) = curl.body else {
        panic!("not multipart")
    };
    assert!(parts[0].file);
    assert_eq!(parts[0].value, "me.png");
    assert_eq!(parts[0].content_type.as_deref(), Some("image/png"));
    assert!(!parts[1].file);
}

#[test]
fn unsupported_options_are_reported() {
    let curl = parse("curl --proxy http://p:1 --whatever http://h/").unwrap();
    assert_eq!(curl.ignored, ["--proxy", "--whatever"]);
    assert_eq!(curl.url, "http://h/");
}

#[test]
fn bad_input() {
    assert!(!is_curl("https://curl.se"));
    assert!(parse("wget http://h/").is_err());
    assert!(parse("curl -X POST").is_err());
    assert!(parse("curl 'http://h/").is_err());
}

#[test]
fn a_request_file_is_written_and_read_back() {
    let dir = std::env::temp_dir().join(format!("brusso-curl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let curl = parse(
        "curl -X POST 'http://h/a?x=1' -H 'X-Id: 7' -H 'Content-Type: application/json' -d '{\n  \"a\": {}\n}' -u u:p",
    )
    .unwrap();
    let file = brusso_run::edit::new_request_from(&dir, "Make it", &curl, false).unwrap();
    let doc = brusso_run::collection::read_document(&file).unwrap();
    assert_eq!(doc.name(), Some("Make it"));
    assert_eq!(doc.method().as_deref(), Some("POST"));
    assert_eq!(doc.url(), Some("http://h/a?x=1"));
    assert_eq!(doc.query_params()[0].name, "x");
    assert_eq!(doc.headers().len(), 2);
    assert_eq!(doc.body_mode(), "json");
    assert_eq!(doc.body("json"), Some("{\n  \"a\": {}\n}"));
    assert_eq!(doc.auth_mode(), "basic");
    assert_eq!(doc.get("auth:basic", "password"), Some("p"));

    let gql = brusso_run::curl::Curl {
        method: "POST".into(),
        url: "http://h/graphql".into(),
        ..Default::default()
    };
    let file = brusso_run::edit::new_request_from(&dir, "Query", &gql, true).unwrap();
    let doc = brusso_run::collection::read_document(&file).unwrap();
    assert_eq!(doc.get("meta", "type"), Some("graphql"));
    assert_eq!(doc.body_mode(), "graphql");
    std::fs::remove_dir_all(&dir).unwrap();
}
