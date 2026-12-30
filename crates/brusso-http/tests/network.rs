//! Client certificates and a collection's proxy.

use std::sync::Arc;

use brusso_http::{
    identity_from_pem, identity_from_pkcs12, Body, Client, ClientCertificate, Network, Options,
    ProxyChoice, Request,
};
use rcgen::{generate_simple_self_signed, CertifiedKey, KeyPair};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;
use tokio_rustls::rustls::pki_types::{pem::PemObject as _, CertificateDer, PrivateKeyDer};
use tokio_rustls::rustls::server::WebPkiClientVerifier;
use tokio_rustls::rustls::{crypto::aws_lc_rs, RootCertStore, ServerConfig};
use tokio_rustls::TlsAcceptor;

fn get(url: String) -> Request {
    Request {
        method: "GET".to_string(),
        url,
        headers: Vec::new(),
        body: None::<Body>,
        auth: None,
        options: Options::default(),
    }
}

fn pair(name: &str) -> CertifiedKey<KeyPair> {
    generate_simple_self_signed(vec![name.to_string()]).unwrap()
}

fn key_of(pair: &CertifiedKey<KeyPair>) -> PrivateKeyDer<'static> {
    PrivateKeyDer::from_pem_slice(pair.signing_key.serialize_pem().as_bytes()).unwrap()
}

/// A TLS server that only talks to clients showing `client`'s certificate.
async fn server(client: &CertifiedKey<KeyPair>) -> (String, Vec<u8>) {
    let own = pair("localhost");
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from(client.cert.der().to_vec()))
        .unwrap();
    let provider = Arc::new(aws_lc_rs::default_provider());
    let verifier = WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider.clone())
        .build()
        .unwrap();
    let config = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_client_cert_verifier(verifier)
        .with_single_cert(vec![own.cert.der().clone()], key_of(&own))
        .unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let Ok(mut stream) = acceptor.accept(socket).await else {
                    return;
                };
                let mut buffer = [0; 4096];
                let _ = stream.read(&mut buffer).await;
                let _ = stream
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                    )
                    .await;
                let _ = stream.shutdown().await;
            });
        }
    });
    (
        format!("https://localhost:{port}/"),
        own.cert.pem().into_bytes(),
    )
}

fn certificate(domain: &str, identity: Result<Vec<u8>, String>) -> Network {
    Network {
        certificates: vec![ClientCertificate {
            domain: domain.to_string(),
            identity,
        }],
        ..Network::default()
    }
}

#[tokio::test]
async fn shows_the_certificate_of_the_matching_domain() {
    let me = pair("me");
    let (url, authority) = server(&me).await;
    let client = Client::builder()
        .no_proxy()
        .authorities(authority)
        .build()
        .unwrap();
    let pem = identity_from_pem(&me.cert.pem(), &me.signing_key.serialize_pem(), "").unwrap();

    assert!(client.send(&get(url.clone())).await.is_err());
    let with = client.with_network(certificate("localhost", Ok(pem.clone())));
    assert_eq!(with.send(&get(url.clone())).await.unwrap().body, b"ok");
    // A certificate for another domain is not shown.
    let other = client.with_network(certificate("example.com", Ok(pem)));
    assert!(other.send(&get(url.clone())).await.is_err());
    // A certificate that could not be read fails its own domain only.
    let broken = client.with_network(certificate("localhost", Err("cannot read x".into())));
    let error = broken.send(&get(url)).await.unwrap_err().to_string();
    assert!(error.contains("cannot read x"), "{error}");
}

#[tokio::test]
async fn reads_a_pfx_file() {
    use p12_keystore::{Certificate, KeyStore, KeyStoreEntry, PrivateKey, PrivateKeyChain};

    let me = pair("me");
    let mut store = KeyStore::new();
    store.add_entry(
        "me",
        KeyStoreEntry::PrivateKeyChain(PrivateKeyChain::new(
            vec![1u8],
            PrivateKey::from_der(&me.signing_key.serialize_der()).unwrap(),
            [Certificate::from_der(me.cert.der()).unwrap()],
        )),
    );
    let pfx = store.writer("open sesame").write().unwrap();

    assert!(identity_from_pkcs12(&pfx, "wrong").is_err());
    let identity = identity_from_pkcs12(&pfx, "open sesame").unwrap();
    let (url, authority) = server(&me).await;
    let client = Client::builder()
        .no_proxy()
        .authorities(authority)
        .build()
        .unwrap()
        .with_network(certificate("localhost", Ok(identity)));
    assert_eq!(client.send(&get(url)).await.unwrap().body, b"ok");
}

#[tokio::test]
async fn sends_through_the_collection_proxy() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buffer = [0; 4096];
            let n = socket.read(&mut buffer).await.unwrap_or(0);
            // Echo what the proxy was asked, headers included.
            let asked = &buffer[..n];
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                asked.len()
            );
            let _ = socket.write_all(head.as_bytes()).await;
            let _ = socket.write_all(asked).await;
        }
    });
    let proxy = |bypass: &str| Network {
        proxy: ProxyChoice::Custom {
            url: format!("http://127.0.0.1:{port}"),
            username: "u".to_string(),
            password: "p".to_string(),
            bypass: bypass.to_string(),
        },
        ..Network::default()
    };
    // The application's own setting points nowhere; the collection's wins.
    let client = Client::builder()
        .proxy("http://127.0.0.1:1")
        .build()
        .unwrap();
    let url = "http://service.invalid/path".to_string();

    let through = client.with_network(proxy(""));
    let asked = through.send(&get(url.clone())).await.unwrap().body;
    let asked = String::from_utf8_lossy(&asked).to_ascii_lowercase();
    assert!(
        asked.starts_with("get http://service.invalid/path "),
        "{asked}"
    );
    assert!(asked.contains("proxy-authorization: basic dtpw"), "{asked}");

    // A bypassed host is reached directly, which fails for this name.
    let bypassed = client.with_network(proxy("*.invalid; other"));
    assert!(bypassed.send(&get(url.clone())).await.is_err());
    let off = client.with_network(Network {
        proxy: ProxyChoice::Off,
        ..Network::default()
    });
    assert!(off.send(&get(url)).await.is_err());
}

#[tokio::test]
async fn sends_through_a_socks_proxy() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buffer = [0; 4096];
            // Greeting, then "no authentication".
            let _ = socket.read(&mut buffer).await;
            let _ = socket.write_all(&[5, 0]).await;
            // Connect request, then success.
            let _ = socket.read(&mut buffer).await;
            let _ = socket.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await;
            let _ = socket.read(&mut buffer).await;
            let _ = socket
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nsocks",
                )
                .await;
        }
    });
    let client = Client::builder().build().unwrap().with_network(Network {
        proxy: ProxyChoice::Custom {
            url: format!("socks5h://127.0.0.1:{port}"),
            username: String::new(),
            password: String::new(),
            bypass: String::new(),
        },
        ..Network::default()
    });
    let response = client
        .send(&get("http://service.invalid/".to_string()))
        .await
        .unwrap();
    assert_eq!(response.body, b"socks");
}
