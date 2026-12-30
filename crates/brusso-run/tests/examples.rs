use std::path::PathBuf;

use brusso_run::examples::{self, Example};

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("brusso-ex-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn example() -> Example {
    Example {
        name: "Found: {one}".into(),
        method: "GET".into(),
        url: "{{baseUrl}}/users/1".into(),
        status: 200,
        status_text: "OK".into(),
        headers: vec![
            ("content-type".into(), "application/json".into()),
            ("set-cookie".into(), "sid=not-to-be-written".into()),
        ],
        body_type: "json".into(),
        body: "{\n  \"id\": 1,\n\n  \"note\": \"}\"\n}".into(),
    }
}

fn round_trip(file: &str, source: &str) {
    let path = folder(file).join(file);
    std::fs::write(&path, source).unwrap();
    examples::add(&path, &example()).unwrap();
    let second = Example {
        name: "Missing".into(),
        status: 404,
        status_text: "Not Found".into(),
        headers: Vec::new(),
        body_type: "text".into(),
        body: "nothing here".into(),
        ..example()
    };
    examples::add(&path, &second).unwrap();
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(!written.contains("not-to-be-written"));
    // Set BRUSSO_KEEP to a folder to check the files with another reader.
    if let Ok(keep) = std::env::var("BRUSSO_KEEP") {
        std::fs::write(PathBuf::from(keep).join(file), &written).unwrap();
    }

    let mut first = example();
    first.headers.pop();
    assert_eq!(examples::list(&path).unwrap(), [first, second.clone()]);
    // The request itself is as it was.
    let doc = brusso_run::collection::read_document(&path).unwrap();
    assert_eq!(doc.url(), Some("{{baseUrl}}/users/1"));

    examples::remove(&path, 0).unwrap();
    assert_eq!(examples::list(&path).unwrap(), [second]);
    examples::remove(&path, 0).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
    assert!(examples::remove(&path, 0).is_err());
}

#[test]
fn bru() {
    round_trip(
        "get.bru",
        "meta {\n  name: Get user\n  type: http\n  seq: 1\n}\n\nget {\n  url: {{baseUrl}}/users/1\n  body: none\n  auth: none\n}\n",
    );
}

#[test]
fn yml() {
    round_trip(
        "get.yml",
        "info:\n  name: Get user\n  type: http\n  seq: 1\n\nhttp:\n  method: GET\n  url: \"{{baseUrl}}/users/1\"\n",
    );
}

#[test]
fn reads_what_bruno_writes() {
    let path = folder("bruno").join("bruno.bru");
    std::fs::write(&path, include_str!("fixtures/bruno-example.bru")).unwrap();
    let list = examples::list(&path).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "Found: {one}");
    assert_eq!((list[0].status, list[0].method.as_str()), (200, "GET"));
    assert_eq!(
        list[0].headers,
        [("x-rate".to_string(), "a: b".to_string())]
    );
    assert!(list[0].body.starts_with("{\n  \"id\": 1,"));
    assert!(list[0].body.ends_with("\"note\": \"}\"\n}"));
}
