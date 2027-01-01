use std::time::Duration;

use brusso_http::{socket, Client, SocketCommand, SocketEvent};
use futures_util::{SinkExt as _, StreamExt as _};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use tokio_tungstenite::tungstenite::Message;

/// Echoes what it gets, after saying which `x-a` header came with it.
async fn echo() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/echo", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut header = String::new();
        #[allow(clippy::result_large_err)]
        let callback = |request: &Request, response: Response| {
            header = request
                .headers()
                .get("x-a")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_string();
            Ok(response)
        };
        let mut socket = tokio_tungstenite::accept_hdr_async(stream, callback)
            .await
            .unwrap();
        socket
            .send(Message::text(format!("x-a is {header}")))
            .await
            .unwrap();
        while let Some(Ok(message)) = socket.next().await {
            if message.is_text() {
                socket.send(message).await.unwrap();
                socket.send(Message::binary(vec![1, 255])).await.unwrap();
            }
        }
    });
    url
}

async fn next(seen: &mut mpsc::UnboundedReceiver<SocketEvent>) -> SocketEvent {
    tokio::time::timeout(Duration::from_secs(5), seen.recv())
        .await
        .expect("no event")
        .expect("the connection ended")
}

#[tokio::test(flavor = "multi_thread")]
async fn sends_receives_and_closes() {
    let url = echo().await;
    let (commands, receiver) = mpsc::unbounded_channel();
    let (events, mut seen) = mpsc::unbounded_channel();
    let task = tokio::spawn(async move {
        let headers = [("x-a".to_string(), "1".to_string())];
        socket(&Client::new().unwrap(), &url, &headers, receiver, |e| {
            let _ = events.send(e);
        })
        .await;
    });
    assert!(matches!(
        next(&mut seen).await,
        SocketEvent::Opened { status: 101, .. }
    ));
    assert_eq!(
        next(&mut seen).await,
        SocketEvent::Received("x-a is 1".into())
    );
    commands.send(SocketCommand::Send("salom".into())).unwrap();
    assert_eq!(next(&mut seen).await, SocketEvent::Sent("salom".into()));
    assert_eq!(next(&mut seen).await, SocketEvent::Received("salom".into()));
    assert_eq!(
        next(&mut seen).await,
        SocketEvent::ReceivedBinary {
            length: 2,
            start: "01 ff".into()
        }
    );
    commands.send(SocketCommand::Close).unwrap();
    assert!(matches!(next(&mut seen).await, SocketEvent::Closed(_)));
    task.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn says_why_it_cannot_connect() {
    // A plain server where TLS is expected: an error, not a crash.
    let url = echo().await.replace("ws://", "wss://");
    let (_commands, receiver) = mpsc::unbounded_channel();
    let mut seen = Vec::new();
    tokio::time::timeout(
        Duration::from_secs(10),
        socket(&Client::new().unwrap(), &url, &[], receiver, |e| {
            seen.push(e)
        }),
    )
    .await
    .unwrap();
    assert!(
        matches!(seen.as_slice(), [SocketEvent::Failed(_)]),
        "{seen:?}"
    );
}
