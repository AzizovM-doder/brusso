//! A WebSocket connection, driven by commands and reporting what happens.

use futures_util::{SinkExt as _, StreamExt as _};
use tokio::sync::mpsc::UnboundedReceiver;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::http::{HeaderName, HeaderValue};
use tokio_tungstenite::tungstenite::Message;

use crate::tunnel::Io;
use crate::Client;

/// What the caller asks of an open connection.
#[derive(Debug)]
pub enum SocketCommand {
    Send(String),
    Close,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocketEvent {
    Opened {
        status: u16,
        headers: Vec<(String, String)>,
    },
    Sent(String),
    Received(String),
    /// A binary message, by its length and its first bytes in hex.
    ReceivedBinary {
        length: usize,
        start: String,
    },
    /// Nothing follows.
    Closed(String),
    /// Nothing follows.
    Failed(String),
}

async fn open(client: &Client, url: &str) -> Result<Box<dyn Io>, String> {
    // The settings are matched as for the HTTP address of the same server.
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| format!("{url}: not an address"))?;
    let scheme = match scheme.to_ascii_lowercase().as_str() {
        "ws" | "http" => "http",
        "wss" | "https" => "https",
        other => return Err(format!("`{other}://` is not a WebSocket address")),
    };
    let http = url::Url::parse(&format!("{scheme}://{rest}")).map_err(|e| format!("{url}: {e}"))?;
    let host = http.host_str().ok_or_else(|| format!("{url}: no host"))?;
    let port = http.port_or_known_default().unwrap_or(80);
    let route = client
        .route(&http, &["http/1.1"])
        .map_err(|e| e.to_string())?;
    route.open(host, port).await.map_err(|e| e.to_string())
}

fn binary(data: &[u8]) -> SocketEvent {
    SocketEvent::ReceivedBinary {
        length: data.len(),
        start: data
            .iter()
            .take(64)
            .map(|b| format!("{b:02x}"))
            .collect::<Vec<_>>()
            .join(" "),
    }
}

/// Connects to `url` and serves the connection until either side closes it, or
/// `commands` has no sender left. The proxy, client certificate and TLS
/// settings are those of `client`.
pub async fn socket(
    client: &Client,
    url: &str,
    headers: &[(String, String)],
    mut commands: UnboundedReceiver<SocketCommand>,
    mut report: impl FnMut(SocketEvent),
) {
    let mut request = match url.into_client_request() {
        Ok(request) => request,
        Err(error) => return report(SocketEvent::Failed(format!("{url}: {error}"))),
    };
    for (name, value) in headers {
        let name = HeaderName::from_bytes(name.as_bytes());
        let (Ok(name), Ok(value)) = (name, HeaderValue::from_str(value)) else {
            return report(SocketEvent::Failed(
                "a header cannot be sent: check its name and value".into(),
            ));
        };
        request.headers_mut().append(name, value);
    }
    // Commands that arrive while connecting wait in the channel; only the end
    // of the channel interrupts, by dropping this future.
    let stream = match open(client, url).await {
        Ok(stream) => stream,
        Err(error) => return report(SocketEvent::Failed(error)),
    };
    let (stream, response) = match tokio_tungstenite::client_async(request, stream).await {
        Ok(connected) => connected,
        Err(error) => return report(SocketEvent::Failed(error.to_string())),
    };
    report(SocketEvent::Opened {
        status: response.status().as_u16(),
        headers: response
            .headers()
            .iter()
            .map(|(n, v)| {
                (
                    n.to_string(),
                    String::from_utf8_lossy(v.as_bytes()).into_owned(),
                )
            })
            .collect(),
    });
    let (mut write, mut read) = stream.split();
    let mut listening = true;
    loop {
        tokio::select! {
            command = commands.recv(), if listening => match command {
                Some(SocketCommand::Send(text)) => {
                    match write.send(Message::text(text.clone())).await {
                        Ok(()) => report(SocketEvent::Sent(text)),
                        Err(error) => return report(SocketEvent::Failed(error.to_string())),
                    }
                }
                Some(SocketCommand::Close) | None => {
                    listening = false;
                    if let Err(error) = write.close().await {
                        return report(SocketEvent::Failed(error.to_string()));
                    }
                }
            },
            message = read.next() => match message {
                Some(Ok(Message::Text(text))) => report(SocketEvent::Received(text.to_string())),
                Some(Ok(Message::Binary(data))) => report(binary(&data)),
                Some(Ok(Message::Close(frame))) => {
                    let reason = frame
                        .map(|f| format!("{} {}", u16::from(f.code), f.reason))
                        .unwrap_or_default();
                    return report(SocketEvent::Closed(reason.trim().to_string()));
                }
                // Pings are answered by the library.
                Some(Ok(_)) => {}
                Some(Err(error)) => return report(SocketEvent::Failed(error.to_string())),
                None => return report(SocketEvent::Closed(String::new())),
            },
        }
    }
}
