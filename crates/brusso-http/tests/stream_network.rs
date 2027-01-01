//! WebSocket and gRPC go through the same proxy and show the same client
//! certificate as HTTP requests.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use brusso_http::{
    grpc, identity_from_pem, socket, Client, ClientCertificate, Network, ProxyChoice, SocketEvent,
};
use futures_util::{SinkExt as _, StreamExt as _};
use rcgen::{generate_simple_self_signed, CertifiedKey, KeyPair};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_rustls::rustls::pki_types::{pem::PemObject as _, CertificateDer, PrivateKeyDer};
use tokio_rustls::rustls::server::WebPkiClientVerifier;
use tokio_rustls::rustls::{crypto::aws_lc_rs, RootCertStore, ServerConfig};
use tokio_rustls::TlsAcceptor;
use tokio_tungstenite::tungstenite::Message;

#[path = "support/greeter.rs"]
mod greeter;

/// An HTTP proxy that tunnels every `CONNECT` to `port` on this computer and
/// records what it was asked.
async fn tunnel(port: u16) -> (String, Arc<Mutex<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(String::new()));
    let record = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut client, _)) = listener.accept().await {
            let record = record.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    let Ok(byte) = client.read_u8().await else {
                        return;
                    };
                    head.push(byte);
                }
                record
                    .lock()
                    .unwrap()
                    .push_str(&String::from_utf8_lossy(&head));
                let mut server = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
                client
                    .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                    .await
                    .unwrap();
                let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
            });
        }
    });
    (address, seen)
}

fn through(proxy: String) -> Client {
    Client::new().unwrap().with_network(Network {
        proxy: ProxyChoice::Custom {
            url: proxy,
            username: "u".into(),
            password: "p".into(),
            bypass: String::new(),
        },
        ..Network::default()
    })
}

/// The first things a WebSocket says after connecting with `client`.
async fn first(client: &Client, url: &str) -> Vec<SocketEvent> {
    let (commands, receiver) = mpsc::unbounded_channel();
    let (events, mut seen) = mpsc::unbounded_channel();
    let (client, url) = (client.clone(), url.to_string());
    let task = tokio::spawn(async move {
        socket(&client, &url, &[], receiver, |e| {
            let _ = events.send(e);
        })
        .await
    });
    let mut found = Vec::new();
    while found.len() < 2 {
        match tokio::time::timeout(Duration::from_secs(5), seen.recv()).await {
            Ok(Some(event)) => {
                let over = matches!(event, SocketEvent::Failed(_));
                found.push(event);
                if over {
                    break;
                }
            }
            _ => break,
        }
    }
    drop(commands);
    task.abort();
    found
}

fn greeted(events: &[SocketEvent]) -> bool {
    events.contains(&SocketEvent::Received("salom".to_string()))
}

async fn greet<S>(stream: S)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else {
        return;
    };
    let _ = socket.send(Message::text("salom")).await;
    while let Some(Ok(_)) = socket.next().await {}
}

#[tokio::test(flavor = "multi_thread")]
async fn websocket_goes_through_the_proxy() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(greet(stream));
        }
    });
    let (proxy, seen) = tunnel(port).await;
    // The name does not resolve: only the proxy can reach it.
    let events = first(&through(proxy), "ws://service.invalid:81/x").await;
    assert!(greeted(&events), "{events:?}");
    let asked = seen.lock().unwrap().clone();
    assert!(
        asked.starts_with("CONNECT service.invalid:81 HTTP/1.1"),
        "{asked}"
    );
    assert!(asked.contains("Proxy-Authorization: Basic dTpw"), "{asked}");
}

fn pair(name: &str) -> CertifiedKey<KeyPair> {
    generate_simple_self_signed(vec![name.to_string()]).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn secure_websocket_shows_the_client_certificate() {
    let (me, own) = (pair("me"), pair("localhost"));
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from(me.cert.der().to_vec()))
        .unwrap();
    let provider = Arc::new(aws_lc_rs::default_provider());
    let verifier = WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider.clone())
        .build()
        .unwrap();
    let key = PrivateKeyDer::from_pem_slice(own.signing_key.serialize_pem().as_bytes()).unwrap();
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_client_cert_verifier(verifier)
        .with_single_cert(vec![own.cert.der().clone()], key)
        .unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("wss://localhost:{}/", listener.local_addr().unwrap().port());
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                if let Ok(stream) = acceptor.accept(stream).await {
                    greet(stream).await;
                }
            });
        }
    });

    let trusting = Client::builder()
        .no_proxy()
        .authorities(own.cert.pem().into_bytes())
        .build()
        .unwrap();
    assert!(!greeted(&first(&trusting, &url).await));
    let identity = identity_from_pem(&me.cert.pem(), &me.signing_key.serialize_pem(), "").unwrap();
    let with = trusting.with_network(Network {
        certificates: vec![ClientCertificate {
            domain: "localhost".into(),
            identity: Ok(identity.clone()),
        }],
        ..Network::default()
    });
    let events = first(&with, &url).await;
    assert!(greeted(&events), "{events:?}");
    // An unknown authority is refused unless verification is off.
    let strict = Client::builder().no_proxy().build().unwrap();
    assert!(!greeted(&first(&strict, &url).await));
    let loose = Client::builder()
        .no_proxy()
        .verify_tls(false)
        .build()
        .unwrap()
        .with_network(Network {
            certificates: vec![ClientCertificate {
                domain: "localhost".into(),
                identity: Ok(identity),
            }],
            ..Network::default()
        });
    assert!(greeted(&first(&loose, &url).await));
}

#[tokio::test(flavor = "multi_thread")]
async fn grpc_goes_through_the_proxy() {
    let port = greeter::serve("127.0.0.1:0").await;
    let (proxy, seen) = tunnel(port).await;
    let pool = grpc::reflect(&through(proxy), "grpc://service.invalid:50051", &[])
        .await
        .unwrap();
    assert_eq!(grpc::methods(&pool).len(), 5);
    assert!(seen
        .lock()
        .unwrap()
        .starts_with("CONNECT service.invalid:50051 HTTP/1.1"));
}
