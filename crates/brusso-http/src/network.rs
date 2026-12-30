//! What a collection says about how to reach servers: client certificates by
//! domain, and a proxy.

use p12_keystore::{KeyStore, Pkcs12ImportPolicy};
use pkcs8::{der::pem::PemLabel as _, EncryptedPrivateKeyInfo, LineEnding, SecretDocument};

/// Network settings of one collection, on top of the application's own.
#[derive(Debug, Clone, Default)]
pub struct Network {
    pub certificates: Vec<ClientCertificate>,
    pub proxy: ProxyChoice,
}

#[derive(Debug, Clone)]
pub struct ClientCertificate {
    /// A host, with `*` for any run of characters and an optional port.
    pub domain: String,
    /// The certificate chain and key in PEM, or why they could not be read.
    pub identity: Result<Vec<u8>, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub enum ProxyChoice {
    /// The application's setting, otherwise the system's.
    #[default]
    Inherit,
    Off,
    Custom {
        url: String,
        username: String,
        password: String,
        /// Hosts reached directly, separated by commas, semicolons or spaces.
        bypass: String,
    },
}

/// `*` matches any run of characters; letters match in either case.
fn glob(pattern: &str, text: &str) -> bool {
    let pattern = pattern.to_ascii_lowercase();
    let text = text.to_ascii_lowercase();
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let mut parts = parts.peekable();
    if parts.peek().is_none() {
        return rest.is_empty();
    }
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            return rest.ends_with(part);
        }
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    true
}

impl ClientCertificate {
    /// Whether this certificate is shown to the server at `url`. Only HTTPS,
    /// and the whole host must match.
    pub fn matches(&self, url: &url::Url) -> bool {
        let Some(host) = url.host_str() else {
            return false;
        };
        if url.scheme() != "https" || self.domain.trim().is_empty() {
            return false;
        }
        let domain = self.domain.trim();
        let domain = domain.strip_prefix("https://").unwrap_or(domain);
        let domain = domain.trim_end_matches('/');
        let port = url.port_or_known_default().unwrap_or(443);
        glob(domain, host) || glob(domain, &format!("{host}:{port}"))
    }
}

fn pem(label: &str, der: &[u8]) -> String {
    let body = crate::util::base64(der);
    let mut pem = format!("-----BEGIN {label}-----\n");
    for line in body.as_bytes().chunks(64) {
        pem.push_str(&String::from_utf8_lossy(line));
        pem.push('\n');
    }
    pem.push_str(&format!("-----END {label}-----\n"));
    pem
}

/// The identity of a PEM certificate and key; an encrypted PKCS#8 key is
/// opened with `passphrase`.
pub fn identity_from_pem(cert: &str, key: &str, passphrase: &str) -> Result<Vec<u8>, String> {
    let key = if key.contains("-----BEGIN ENCRYPTED PRIVATE KEY-----") {
        let start = key
            .find("-----BEGIN ENCRYPTED PRIVATE KEY-----")
            .unwrap_or_default();
        let (label, document) = SecretDocument::from_pem(key[start..].trim())
            .map_err(|e| format!("the key is not valid PEM: {e}"))?;
        EncryptedPrivateKeyInfo::validate_pem_label(label)
            .map_err(|e| format!("the key is not valid: {e}"))?;
        let encrypted = EncryptedPrivateKeyInfo::try_from(document.as_bytes())
            .map_err(|e| format!("the key is not valid: {e}"))?;
        let open = encrypted
            .decrypt(passphrase)
            .map_err(|_| "wrong passphrase for the key".to_string())?;
        open.to_pem("PRIVATE KEY", LineEnding::LF)
            .map_err(|e| format!("the key is not valid: {e}"))?
            .to_string()
    } else if key.contains("Proc-Type: 4,ENCRYPTED") {
        return Err(
            "this encrypted key format is not supported; convert it with \
             `openssl pkcs8 -topk8`"
                .to_string(),
        );
    } else {
        key.to_string()
    };
    Ok(format!("{}\n{}\n", cert.trim(), key.trim()).into_bytes())
}

/// The identity inside a PKCS#12 (`.pfx`, `.p12`) file.
pub fn identity_from_pkcs12(data: &[u8], passphrase: &str) -> Result<Vec<u8>, String> {
    let store = KeyStore::from_pkcs12(data, passphrase, Pkcs12ImportPolicy::Relaxed)
        .map_err(|e| format!("cannot open the PFX file (wrong passphrase?): {e}"))?;
    let (_, chain) = store
        .private_key_chain()
        .ok_or_else(|| "the PFX file has no private key".to_string())?;
    let mut identity: String = chain
        .certs()
        .iter()
        .map(|c| pem("CERTIFICATE", c.as_der()))
        .collect();
    if identity.is_empty() {
        return Err("the PFX file has no certificate".to_string());
    }
    identity.push_str(&pem("PRIVATE KEY", chain.key().as_der()));
    Ok(identity.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(domain: &str, url: &str) -> bool {
        let certificate = ClientCertificate {
            domain: domain.to_string(),
            identity: Ok(Vec::new()),
        };
        certificate.matches(&url::Url::parse(url).unwrap())
    }

    #[test]
    fn matches_whole_hosts_over_https_only() {
        assert!(matches("api.example.com", "https://api.example.com/x"));
        assert!(matches("*.example.com", "https://API.example.com/x"));
        assert!(matches("localhost:8443", "https://localhost:8443/"));
        assert!(matches("localhost", "https://localhost:8443/"));
        assert!(!matches("api.example.com", "http://api.example.com/"));
        assert!(!matches(
            "api.example.com",
            "https://api.example.com.evil.test/"
        ));
        assert!(!matches(
            "*.example.com",
            "https://evil.test/?a.example.com"
        ));
        assert!(!matches("", "https://api.example.com/"));
    }
}
