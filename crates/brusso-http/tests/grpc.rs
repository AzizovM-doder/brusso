mod support {
    pub mod greeter;
}

use std::time::Duration;

use brusso_http::grpc::{self, GrpcEvent};
use brusso_http::SocketCommand;
use support::greeter;
use tokio::sync::mpsc::unbounded_channel;

/// Makes a call, sending `messages` and then closing, and collects the events.
async fn run(
    url: &str,
    path: &str,
    metadata: &[(&str, &str)],
    messages: &[&str],
) -> Vec<GrpcEvent> {
    let method = grpc::find_method(&greeter::pool(), path).unwrap();
    let metadata: Vec<(String, String)> = metadata
        .iter()
        .map(|(n, v)| (n.to_string(), v.to_string()))
        .collect();
    let (commands, receiver) = unbounded_channel();
    for message in messages {
        commands
            .send(SocketCommand::Send(message.to_string()))
            .unwrap();
    }
    commands.send(SocketCommand::Close).unwrap();
    let mut events = Vec::new();
    tokio::time::timeout(
        Duration::from_secs(10),
        grpc::call(
            &brusso_http::Client::new().unwrap(),
            url,
            method,
            &metadata,
            receiver,
            |e| events.push(e),
        ),
    )
    .await
    .expect("the call did not end");
    events
}

fn received(events: &[GrpcEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            GrpcEvent::Received(json) => {
                let value: serde_json::Value = serde_json::from_str(json).unwrap();
                Some(value["message"].as_str().unwrap().to_string())
            }
            _ => None,
        })
        .collect()
}

fn status(events: &[GrpcEvent]) -> (i32, String) {
    match events.last().unwrap() {
        GrpcEvent::Finished { code, message, .. } => (*code, message.clone()),
        other => panic!("no status: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn all_four_kinds_of_method() {
    let url = format!("grpc://127.0.0.1:{}", greeter::serve("127.0.0.1:0").await);

    let events = run(
        &url,
        "/test.Greeter/SayHello",
        &[("X-Who", "tests")],
        &[r#"{"name":"Jon","tag":{"label":"a"}}"#],
    )
    .await;
    assert_eq!(received(&events), ["Salom, Jon! (tests)"]);
    assert_eq!(status(&events).0, 0);

    let events = run(&url, "/test.Greeter/ListHellos", &[], &[r#"{"name":"A"}"#]).await;
    assert_eq!(
        received(&events),
        ["Salom 1, A", "Salom 2, A", "Salom 3, A"]
    );

    let two = [r#"{"name":"A"}"#, r#"{"name":"B"}"#];
    let events = run(&url, "/test.Greeter/Collect", &[], &two).await;
    assert_eq!(received(&events), ["A, B"]);

    let events = run(&url, "/test.Greeter/Chat", &[], &two).await;
    assert_eq!(received(&events), ["echo A", "echo B"]);
    assert_eq!(status(&events).0, 0);

    let events = run(&url, "/test.Greeter/Fail", &[], &["{}"]).await;
    assert_eq!(status(&events), (5, "no such user".to_string()));

    let events = run(&url, "/test.Greeter/SayHello", &[], &[r#"{"nope":1}"#]).await;
    assert!(matches!(events.last(), Some(GrpcEvent::Failed(e)) if e.contains("nope")));

    let events = run("grpc://127.0.0.1:1", "/test.Greeter/SayHello", &[], &["{}"]).await;
    assert!(matches!(events.as_slice(), [GrpcEvent::Failed(_)]));
}

#[tokio::test(flavor = "multi_thread")]
async fn reflection_gives_the_same_methods() {
    let url = format!("127.0.0.1:{}", greeter::serve("127.0.0.1:0").await);
    let pool = grpc::reflect(&brusso_http::Client::new().unwrap(), &url, &[])
        .await
        .unwrap();
    let paths: Vec<String> = grpc::methods(&pool).iter().map(grpc::method_path).collect();
    assert_eq!(paths.len(), 5);
    assert_eq!(paths[0], "/test.Greeter/SayHello");
    let method = grpc::find_method(&pool, "test.Greeter/Chat").unwrap();
    assert_eq!(grpc::method_type(&method), "bidi-streaming");
    let template: serde_json::Value =
        serde_json::from_str(&grpc::template(&method.input())).unwrap();
    assert_eq!(template["name"], "");
    assert_eq!(template["times"], 0);
}
