//! A byte stream to a server for the protocols reqwest does not carry
//! (WebSocket and gRPC): through the same proxy, with the same client
//! certificate and the same TLS settings as HTTP requests.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use rustls_pki_types::pem::PemObject as _;
use rustls_pki_types::{CertificateDer, PrivateKeyDer, ServerName, UnixTime};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::TcpStream;
use tokio_rustls::rustls::client::danger::{
    HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier,
};
use tokio_rustls::rustls::{self, ClientConfig, DigitallySignedStruct, SignatureScheme};
use tokio_rustls::TlsConnector;

use crate::util::base64;

pub trait Io: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Io for T {}

/// A proxy to go through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Proxy {
    pub kind: ProxyKind,
    pub host: String,
    pub port: u16,
    /// User name and password.
    pub login: Option<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProxyKind {
    Http,
    /// HTTP `CONNECT` over TLS.
    Https,
    Socks5,
}

impl Proxy {
    /// Reads `[scheme://][user:password@]host[:port]`.
    pub fn parse(address: &str) -> Result<Proxy, String> {
        let address = address.trim();
        let full = if address.contains("://") {
            address.to_string()
        } else {
            format!("http://{address}")
        };
        let url = url::Url::parse(&full).map_err(|e| format!("invalid proxy: {e}"))?;
        let kind = match url.scheme() {
            "http" => ProxyKind::Http,
            "https" => ProxyKind::Https,
            "socks5" | "socks5h" => ProxyKind::Socks5,
            other => return Err(format!("a `{other}` proxy is not supported here")),
        };
        let host = url
            .host_str()
            .ok_or("the proxy has no host")?
            .trim_matches(['[', ']'])
            .to_string();
        let port = url.port().unwrap_or(match kind {
            ProxyKind::Http => 80,
            ProxyKind::Https => 443,
            ProxyKind::Socks5 => 1080,
        });
        let decoded = |text: &str| {
            percent_encoding::percent_decode_str(text)
                .decode_utf8_lossy()
                .into_owned()
        };
        let login = (!url.username().is_empty()).then(|| {
            (
                decoded(url.username()),
                decoded(url.password().unwrap_or_default()),
            )
        });
        Ok(Proxy {
            kind,
            host,
            port,
            login,
        })
    }
}

/// Whether `host` is on a list such as `NO_PROXY`: names and their
/// subdomains, separated by commas, semicolons or spaces; `*` is every host.
pub(crate) fn bypassed(list: &str, host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    list.split([',', ';', ' '])
        .map(|entry| entry.trim().to_ascii_lowercase())
        .filter(|entry| !entry.is_empty())
        .any(|entry| {
            if entry == "*" {
                return true;
            }
            let name = entry.trim_start_matches('*').trim_start_matches('.');
            host == name || host.ends_with(&format!(".{name}"))
        })
}

/// How to reach one server.
#[derive(Clone)]
pub(crate) struct Route {
    pub proxy: Option<Proxy>,
    /// `None` for plain text.
    pub tls: Option<Arc<ClientConfig>>,
    /// Used to reach an `https://` proxy.
    pub proxy_tls: Arc<ClientConfig>,
    pub timeout: Option<Duration>,
}

impl Route {
    /// Opens the stream to `host:port`.
    pub async fn open(&self, host: &str, port: u16) -> io::Result<Box<dyn Io>> {
        let opening = self.open_now(host, port);
        match self.timeout {
            Some(limit) => tokio::time::timeout(limit, opening)
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "connection timed out"))?,
            None => opening.await,
        }
    }

    async fn open_now(&self, host: &str, port: u16) -> io::Result<Box<dyn Io>> {
        let host = host.trim_matches(['[', ']']);
        let stream: Box<dyn Io> = match &self.proxy {
            None => Box::new(TcpStream::connect((host, port)).await?),
            Some(proxy) => {
                let tcp = TcpStream::connect((proxy.host.as_str(), proxy.port))
                    .await
                    .map_err(|e| {
                        io::Error::new(e.kind(), format!("cannot reach the proxy: {e}"))
                    })?;
                match proxy.kind {
                    ProxyKind::Http => Box::new(connect_tunnel(tcp, proxy, host, port).await?),
                    ProxyKind::Https => {
                        let tls = secure(tcp, self.proxy_tls.clone(), &proxy.host).await?;
                        Box::new(connect_tunnel(tls, proxy, host, port).await?)
                    }
                    ProxyKind::Socks5 => Box::new(socks5(tcp, proxy, host, port).await?),
                }
            }
        };
        match &self.tls {
            None => Ok(stream),
            Some(config) => Ok(Box::new(secure(stream, config.clone(), host).await?)),
        }
    }
}

async fn secure<S: Io>(
    stream: S,
    config: Arc<ClientConfig>,
    host: &str,
) -> io::Result<tokio_rustls::client::TlsStream<S>> {
    let name = ServerName::try_from(host.to_string())
        .map_err(|_| io::Error::other(format!("`{host}` is not a server name")))?;
    TlsConnector::from(config).connect(name, stream).await
}

/// Asks an HTTP proxy to pass bytes through to `host:port`.
async fn connect_tunnel<S: Io>(
    mut stream: S,
    proxy: &Proxy,
    host: &str,
    port: u16,
) -> io::Result<S> {
    let target = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    if target.contains(['\r', '\n', ' ']) {
        return Err(io::Error::other("the address has spaces in it"));
    }
    let mut request = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n");
    if let Some((user, password)) = &proxy.login {
        let login = base64(format!("{user}:{password}").as_bytes());
        request.push_str(&format!("Proxy-Authorization: Basic {login}\r\n"));
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes()).await?;
    stream.flush().await?;
    // One byte at a time: nothing of what follows the answer may be taken.
    let mut answer = Vec::new();
    while !answer.ends_with(b"\r\n\r\n") {
        if answer.len() > 16 * 1024 {
            return Err(io::Error::other("the proxy answer is too long"));
        }
        answer.push(stream.read_u8().await?);
    }
    let first = String::from_utf8_lossy(&answer);
    let first = first.lines().next().unwrap_or_default();
    if first.split_whitespace().nth(1) != Some("200") {
        return Err(io::Error::other(format!("the proxy refused: {first}")));
    }
    Ok(stream)
}

/// The SOCKS 5 handshake (RFC 1928, 1929). The proxy looks the name up.
async fn socks5<S: Io>(mut stream: S, proxy: &Proxy, host: &str, port: u16) -> io::Result<S> {
    let refused = |what: &str| io::Error::other(format!("the SOCKS proxy {what}"));
    let method: u8 = if proxy.login.is_some() { 2 } else { 0 };
    stream.write_all(&[5, 1, method]).await?;
    let mut chosen = [0; 2];
    stream.read_exact(&mut chosen).await?;
    if chosen != [5, method] {
        return Err(refused("does not accept this way of logging in"));
    }
    if let Some((user, password)) = &proxy.login {
        let (Ok(user_len), Ok(password_len)) =
            (u8::try_from(user.len()), u8::try_from(password.len()))
        else {
            return Err(refused("login is too long"));
        };
        let mut login = vec![1, user_len];
        login.extend_from_slice(user.as_bytes());
        login.push(password_len);
        login.extend_from_slice(password.as_bytes());
        stream.write_all(&login).await?;
        let mut answer = [0; 2];
        stream.read_exact(&mut answer).await?;
        if answer[1] != 0 {
            return Err(refused("refused the user name or password"));
        }
    }
    let length = u8::try_from(host.len()).map_err(|_| refused("cannot take so long a name"))?;
    let mut request = vec![5, 1, 0, 3, length];
    request.extend_from_slice(host.as_bytes());
    request.extend_from_slice(&port.to_be_bytes());
    stream.write_all(&request).await?;
    let mut head = [0; 4];
    stream.read_exact(&mut head).await?;
    if head[1] != 0 {
        return Err(refused(&format!("could not connect (code {})", head[1])));
    }
    // The address it answers with is not needed, only passed over.
    let skip = match head[3] {
        1 => 4,
        4 => 16,
        3 => usize::from(stream.read_u8().await?),
        _ => return Err(refused("sent an unknown answer")),
    };
    let mut rest = vec![0; skip + 2];
    stream.read_exact(&mut rest).await?;
    Ok(stream)
}

/// Accepts any certificate, for when verification is switched off.
#[derive(Debug)]
struct Anything(Arc<rustls::crypto::CryptoProvider>);

impl ServerCertVerifier for Anything {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// The TLS settings: the system's authorities and `extra` ones (PEM), an
/// identity (certificate chain and key in PEM) and the ALPN protocols.
pub(crate) fn tls_config(
    verify: bool,
    extra: Option<&[u8]>,
    identity: Option<&[u8]>,
    alpn: &[&str],
) -> Result<Arc<ClientConfig>, String> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?;
    let builder = if verify {
        let mut roots = rustls::RootCertStore::empty();
        roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
        if let Some(pem) = extra {
            for certificate in CertificateDer::pem_slice_iter(pem) {
                let certificate =
                    certificate.map_err(|e| format!("invalid CA certificate: {e}"))?;
                roots
                    .add(certificate)
                    .map_err(|e| format!("invalid CA certificate: {e}"))?;
            }
        }
        builder.with_root_certificates(roots)
    } else {
        builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(Anything(provider)))
    };
    let mut config = match identity {
        None => builder.with_no_client_auth(),
        Some(pem) => {
            let chain = CertificateDer::pem_slice_iter(pem)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("client certificate: {e}"))?;
            let key = PrivateKeyDer::from_pem_slice(pem)
                .map_err(|e| format!("client certificate key: {e}"))?;
            builder
                .with_client_auth_cert(chain, key)
                .map_err(|e| format!("client certificate: {e}"))?
        }
    };
    config.alpn_protocols = alpn.iter().map(|p| p.as_bytes().to_vec()).collect();
    Ok(Arc::new(config))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_proxy_addresses_and_bypass_lists() {
        let proxy = Proxy::parse("http://a%40b:p@proxy.test:3128").unwrap();
        assert_eq!((proxy.kind, proxy.port), (ProxyKind::Http, 3128));
        assert_eq!(proxy.login, Some(("a@b".into(), "p".into())));
        assert_eq!(Proxy::parse("proxy.test").unwrap().port, 80);
        assert_eq!(Proxy::parse("socks5://h").unwrap().port, 1080);
        assert!(Proxy::parse("socks4://h").is_err());

        assert!(bypassed("*", "a.test"));
        assert!(bypassed("localhost, .example.com", "api.example.com"));
        assert!(bypassed("*.example.com", "example.com"));
        assert!(!bypassed("example.com", "badexample.com"));
        assert!(!bypassed("", "a.test"));
    }
}
