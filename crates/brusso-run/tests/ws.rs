use std::path::PathBuf;

use brusso_run::{save, ws, Context};

fn copy(name: &str, content: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("brusso-ws-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, content).unwrap();
    path
}

fn check(name: &str, source: &str) {
    let path = copy(name, source);
    let doc = brusso_run::collection::read_document(&path).unwrap();
    assert!(ws::is_websocket(&doc));
    assert_eq!(ws::url(&doc), "ws://x/echo");
    let mut messages = ws::messages(&doc);
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0].name, "hello");
    assert_eq!(messages[0].kind, "json");
    assert_eq!(messages[0].content, "{\n  \"hello\": 1\n}");
    assert_eq!(messages[1].content, "ping");

    // Unchanged, the file stays as it is.
    assert_eq!(save::save(&path, &doc, source, false).unwrap(), source);

    let mut edited = doc.clone();
    messages[1].content = "pong {{who}}".into();
    messages.push(ws::Message {
        name: "third".into(),
        kind: "text".into(),
        content: "3".into(),
    });
    ws::set_messages(&mut edited, &messages);
    let written = save::save(&path, &edited, source, false).unwrap();
    let again = brusso_run::collection::read_document(&path).unwrap();
    assert_eq!(ws::messages(&again), messages);
    assert_eq!(ws::url(&again), "ws://x/echo");
    assert_eq!(again.headers(), doc.headers());
    // Set BRUSSO_KEEP to a folder to check the files with another reader.
    if let Ok(keep) = std::env::var("BRUSSO_KEEP") {
        std::fs::write(PathBuf::from(keep).join(name), written).unwrap();
    }

    let mut context = Context::new(brusso_http::Client::new().unwrap());
    context.global = vec![("who".into(), "Jon".into())];
    let target = context.socket_target(&path, &again).unwrap();
    assert_eq!(target.url, "ws://x/echo");
    assert!(target.headers.contains(&("x-a".into(), "1".into())));
    assert_eq!(context.filled(&path, &again, "pong {{who}}"), "pong Jon");
}

#[test]
fn bru() {
    check("ws.bru", include_str!("fixtures/ws.bru"));
}

#[test]
fn yml() {
    check("ws.yml", include_str!("fixtures/ws.yml"));
}

#[test]
fn new_requests_read_back() {
    for (name, manifest, content) in [
        (
            "bru",
            "bruno.json",
            "{\"version\":\"1\",\"name\":\"a\",\"type\":\"collection\"}",
        ),
        (
            "yml",
            "opencollection.yml",
            "opencollection: 1.0.0\ninfo:\n  name: a\n",
        ),
    ] {
        let root = copy(manifest, content).parent().unwrap().join(name);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(manifest), content).unwrap();
        let file = brusso_run::edit::new_socket_request(&root, "Chat", "ws://x/chat").unwrap();
        let doc = brusso_run::collection::read_document(&file).unwrap();
        assert!(ws::is_websocket(&doc), "{name}");
        assert_eq!(ws::url(&doc), "ws://x/chat");
        assert_eq!(ws::messages(&doc).len(), 1);
        if let Ok(keep) = std::env::var("BRUSSO_KEEP") {
            std::fs::copy(&file, PathBuf::from(keep).join(file.file_name().unwrap())).unwrap();
        }
    }
}
