//! The parts of the UI that need no window.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use brusso_bru::{parse, KeyValue, MultipartField, PartValue};
use brusso_http::{prepare, Body, Client, Request, Variables};
use brusso_ui::collection::{Collection, RowKind};
use brusso_ui::{draft, response, runner};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn demo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/demo-collection")
}

fn pair(name: &str, value: &str, enabled: bool) -> KeyValue {
    KeyValue {
        name: name.to_string(),
        value: value.to_string(),
        enabled,
        description: String::new(),
    }
}

const GET: &str = "get {\n  url: http://api.test/users?page=1\n  body: none\n  auth: none\n}\n\nparams:query {\n  page: 1\n  ~debug: true\n}\n";

#[test]
fn loads_the_demo_collection_in_order() {
    let collection = Collection::open(&demo()).unwrap();
    assert_eq!(collection.name, "Demo API");
    assert_eq!(collection.environments.len(), 1);
    assert_eq!(collection.environments[0].name, "demo");

    let rows = collection.rows(&HashSet::new());
    let names: Vec<_> = rows.iter().map(|r| (r.depth, r.name.as_str())).collect();
    assert_eq!(
        names,
        [
            (0, "Users"),
            (1, "Get users"),
            (1, "Create user"),
            (1, "Delete user"),
            (0, "Posts"),
            (1, "Update post"),
            (1, "Patch post"),
        ]
    );
    assert!(
        matches!(&rows[1].kind, RowKind::Request { method: Some(m), broken: false } if m == "GET")
    );

    let collapsed = HashSet::from([rows[0].path.clone()]);
    assert_eq!(collection.rows(&collapsed).len(), 4);
}

#[test]
fn every_demo_request_can_be_prepared() {
    let collection = Collection::open(&demo()).unwrap();
    let environment = &collection.environments[0].environment;
    for row in collection.rows(&HashSet::new()) {
        if matches!(row.kind, RowKind::Request { .. }) {
            let doc = brusso_ui::collection::read_document(&row.path).unwrap();
            let vars = brusso_http::variables(&doc, Some(environment));
            let prepared = prepare(&doc, &vars).unwrap();
            assert!(prepared.unresolved.is_empty(), "{}", row.name);
        }
    }
}

#[test]
fn a_broken_file_is_listed_and_a_symlink_loop_is_ignored() {
    let root = std::env::temp_dir().join(format!("brusso-tree-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("sub")).unwrap();
    fs::write(root.join("bad.bru"), "get {\n  url: x\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&root, root.join("sub/loop")).unwrap();

    let rows = Collection::open(&root).unwrap().rows(&HashSet::new());
    fs::remove_dir_all(&root).unwrap();
    assert_eq!(rows.len(), 2);
    assert!(matches!(
        rows[1].kind,
        RowKind::Request { broken: true, .. }
    ));
}

#[test]
fn editing_the_url_updates_the_parameters_and_keeps_disabled_ones() {
    let mut doc = parse(GET).unwrap();
    draft::set_url(&mut doc, "http://api.test/users?page=2&q={{term}}");
    assert_eq!(
        doc.query_params(),
        [
            pair("page", "2", true),
            pair("q", "{{term}}", true),
            pair("debug", "true", false),
        ]
    );
}

#[test]
fn editing_the_parameters_rewrites_the_url() {
    let mut doc = parse(GET).unwrap();
    draft::set_query_params(
        &mut doc,
        &[pair("q", "a&b#c", true), pair("page", "1", false)],
    );
    assert_eq!(doc.url(), Some("http://api.test/users?q=a%26b%23c"));

    draft::set_query_params(&mut doc, &[]);
    assert_eq!(doc.url(), Some("http://api.test/users"));
    assert!(doc.block("params:query").is_none());
}

#[test]
fn path_parameters_follow_the_url() {
    let mut doc = parse(GET).unwrap();
    draft::set_url(&mut doc, "http://localhost:3000/users/:id/posts/:post");
    let names: Vec<_> = doc.path_params().into_iter().map(|p| p.name).collect();
    assert_eq!(names, ["id", "post"]);

    draft::set_rows(&mut doc, "params:path", &[pair("id", "7", true)]);
    draft::set_url(&mut doc, "http://localhost:3000/users/:id");
    assert_eq!(doc.path_params(), [pair("id", "7", true)]);
}

#[test]
fn edits_are_what_gets_sent_and_saved_text_stays_valid() {
    let mut doc = parse(GET).unwrap();
    draft::set_method(&mut doc, "POST");
    draft::set_body_mode(&mut doc, "json");
    draft::set_body(&mut doc, "json", "{\n  \"a\": 1\n}");
    draft::set_rows(&mut doc, "headers", &[pair("X-Test", "yes", true)]);
    draft::set_auth_mode(&mut doc, "bearer");
    draft::set_field(&mut doc, "auth:bearer", "token", "secret");

    let again = parse(&doc.to_bru().unwrap()).unwrap();
    let request = prepare(&again, &Variables::new()).unwrap().request;
    assert_eq!(request.method, "POST");
    assert_eq!(
        request.body,
        Some(Body::Bytes(b"{\n  \"a\": 1\n}".to_vec()))
    );
    assert!(request.headers.contains(&("X-Test".into(), "yes".into())));
    assert!(request
        .headers
        .contains(&("authorization".into(), "Bearer secret".into())));
}

#[test]
fn custom_methods_use_the_http_block() {
    let mut doc = parse(GET).unwrap();
    draft::set_method(&mut doc, "PURGE");
    assert_eq!(doc.method().as_deref(), Some("PURGE"));
    draft::set_method(&mut doc, "DELETE");
    assert_eq!(doc.method().as_deref(), Some("DELETE"));
    assert!(doc.get("delete", "method").is_none());
}

#[test]
fn sizes_are_readable() {
    assert_eq!(response::format_size(512), "512B");
    assert_eq!(response::format_size(1280), "1.25KB");
    assert_eq!(response::format_size(3 * 1024 * 1024), "3.00MB");
    assert_eq!(response::format_duration(15), "15ms");
    assert_eq!(response::format_duration(1234), "1.23s");
}

#[test]
fn json_is_indented_without_rewriting_values() {
    let pretty = response::pretty_json(
        r#"{"b":12345678901234567890,"a":[],"s":"{x, y}: \"z\"","n":[1.50,null]}"#,
    )
    .unwrap();
    assert_eq!(
        pretty,
        "{\n  \"b\": 12345678901234567890,\n  \"a\": [],\n  \"s\": \"{x, y}: \\\"z\\\"\",\n  \"n\": [\n    1.50,\n    null\n  ]\n}"
    );
    assert_eq!(response::pretty_json("<html>"), None);
}

#[test]
fn binary_and_huge_bodies_are_not_dumped_into_the_editor() {
    let binary = response::display_body(Some("image/png"), b"\x89PNG\0\0");
    assert!(binary.text.is_empty());
    assert!(binary.note.unwrap().starts_with("Binary"));

    let huge = vec![b'a'; response::MAX_DISPLAY + 10];
    let cut = response::display_body(None, &huge);
    assert_eq!(cut.text.len(), response::MAX_DISPLAY);
    assert!(cut.note.is_some());
}

/// `InFlight` is awaited here from a runtime that is not the sending one, as
/// GPUI's executor does.
#[tokio::test]
async fn sends_and_cancels() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let client = Client::builder().no_proxy().build().unwrap();
    let request = Request {
        method: "GET".into(),
        url,
        ..Request::default()
    };

    let in_flight = runner::send(client.clone(), request.clone()).unwrap();
    let (mut socket, _) = listener.accept().await.unwrap();
    let mut buffer = [0; 1024];
    assert!(socket.read(&mut buffer).await.unwrap() > 0);
    socket
        .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok")
        .await
        .unwrap();
    assert_eq!(in_flight.await.unwrap().body, b"ok");

    // Dropping the future closes the connection of an unanswered request.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let request = Request {
        url: format!("http://{}/", listener.local_addr().unwrap()),
        ..request
    };
    let in_flight = runner::send(client, request).unwrap();
    let (mut socket, _) = listener.accept().await.unwrap();
    assert!(socket.read(&mut buffer).await.unwrap() > 0);
    drop(in_flight);
    let closed = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while socket.read(&mut buffer).await.is_ok_and(|n| n > 0) {}
    });
    closed.await.expect("the connection stayed open");
}

const FORM: &str = "post {\n  url: http://a\n  body: multipartForm\n}\n\nbody:multipart-form {\n  a: 1\n  @description('pic')\n  f: @file(x.png) @contentType(image/png)\n  note: '''\n    one\n    two\n  '''\n  f: @file(y.png)\n}\n\ndocs {\n  keep\n}\n";

#[test]
fn form_data_rows_change_only_what_was_edited() {
    let original = parse(FORM).unwrap();
    let mut doc = original.clone();
    let mut rows = draft::multipart_rows(&doc);

    // Writing the rows back untouched changes nothing, even though a one-line
    // input shows the multiline value without its line break.
    rows[2].field.value = PartValue::Text("onetwo".into());
    draft::set_multipart(&mut doc, &rows);
    assert_eq!(doc, original);

    // The second of two fields with one name is edited, the first removed.
    rows[3].field.value = PartValue::Files(vec!["y.png".into(), "z.png".into()]);
    rows.remove(1);
    rows[0].field.enabled = false;
    rows.push(draft::MultipartRow {
        original: None,
        field: MultipartField {
            name: String::new(),
            value: PartValue::Text(String::new()),
            content_type: None,
            enabled: true,
        },
    });
    draft::set_multipart(&mut doc, &rows);
    assert_eq!(
        doc.update(FORM).unwrap(),
        "post {\n  url: http://a\n  body: multipartForm\n}\n\nbody:multipart-form {\n  ~a: 1\n  note: '''\n    one\n    two\n  '''\n  f: @file(y.png|z.png)\n}\n\ndocs {\n  keep\n}\n"
    );

    draft::set_multipart(&mut doc, &[]);
    assert!(doc.block("body:multipart-form").is_none());
}

#[test]
fn prettify_keeps_variables() {
    let pretty =
        brusso_ui::response::pretty_template(r#"{"id":{{id}},"n":"{{name}}","a":[{{x}}]}"#)
            .unwrap();
    assert_eq!(
        pretty,
        "{\n  \"id\": {{id}},\n  \"n\": \"{{name}}\",\n  \"a\": [\n    {{x}}\n  ]\n}"
    );
    assert_eq!(brusso_ui::response::pretty_template("{oops"), None);
}
