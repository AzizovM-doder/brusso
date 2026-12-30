use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use brusso_http::{Client, Request, StreamEvent};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

/// Answers one request with an event stream, ending it only when told to.
async fn server() -> (String, tokio::sync::oneshot::Sender<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/events", listener.local_addr().unwrap());
    let (end, ended) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buffer = [0; 4096];
        let _ = socket.read(&mut buffer).await.unwrap();
        socket
            .write_all(
                b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\
                  connection: close\r\n\r\ndata: one\n\n",
            )
            .await
            .unwrap();
        let _ = ended.await;
        socket.write_all(b"data: two\n\n").await.unwrap();
    });
    (url, end)
}

#[tokio::test(flavor = "multi_thread")]
async fn reports_events_while_the_stream_is_open() {
    let (url, end) = server().await;
    let (sender, receiver) = mpsc::channel();
    let end = Arc::new(Mutex::new(Some(end)));
    let watch: brusso_http::StreamListener = Arc::new(move |event| {
        if matches!(event, StreamEvent::Data(_)) {
            // The first event is here, so the server may go on.
            if let Some(end) = end.lock().unwrap().take() {
                let _ = end.send(());
            }
        }
        let _ = sender.send(event);
    });
    let request = Request {
        method: "GET".into(),
        url,
        ..Request::default()
    };
    let client = Client::builder().no_proxy().build().unwrap();
    let response = tokio::time::timeout(
        Duration::from_secs(5),
        client.send_watched(&request, Some(&watch)),
    )
    .await
    .expect("the first event never arrived")
    .unwrap();

    assert_eq!(response.body, b"data: one\n\ndata: two\n\n");
    let events: Vec<StreamEvent> = receiver.try_iter().collect();
    assert!(matches!(
        &events[0],
        StreamEvent::Opened { status: 200, .. }
    ));
    let data: Vec<u8> = events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::Data(data) => Some(data.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(data, response.body);
}
