//! Akamai EdgeGrid (`EG1-HMAC-SHA256`).

use sha2::Sha256;

use super::Outgoing;
use crate::util::{base64, hash, hmac, uuid, Utc};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EdgeGrid {
    pub access_token: String,
    pub client_token: String,
    pub client_secret: String,
    pub nonce: String,
    pub timestamp: String,
    /// Replaces scheme and host, for requests that go through a proxy.
    pub base_url: String,
    /// Comma separated header names.
    pub headers_to_sign: String,
    pub max_body_size: Option<usize>,
}

/// How much of a POST body is signed by default.
const MAX_BODY: usize = 131_072;

impl EdgeGrid {
    pub(super) fn sign(&self, request: &mut Outgoing<'_>) -> Result<(), String> {
        let now = Utc::now();
        let timestamp = if self.timestamp.is_empty() {
            format!(
                "{:04}{:02}{:02}T{:02}:{:02}:{:02}+0000",
                now.year, now.month, now.day, now.hour, now.minute, now.second
            )
        } else {
            self.timestamp.clone()
        };
        let nonce = if self.nonce.is_empty() {
            uuid()
        } else {
            self.nonce.clone()
        };
        let base = match self.base_url.as_str() {
            "" => None,
            text => Some(url::Url::parse(text).map_err(|e| format!("EdgeGrid base URL: {e}"))?),
        };
        let origin = base.as_ref().unwrap_or(request.url);
        let host = match (origin.host_str(), origin.port()) {
            (Some(host), Some(port)) => format!("{host}:{port}"),
            (Some(host), None) => host.to_string(),
            _ => return Err("EdgeGrid needs a host".to_string()),
        };
        let mut path = request.url.path().to_string();
        if let Some(query) = request.url.query() {
            path = format!("{path}?{query}");
        }
        let signed_headers: String = self
            .headers_to_sign
            .split(',')
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .filter_map(|name| {
                let value = request.header(name)?;
                let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
                Some(format!("{}:{value}\t", name.to_ascii_lowercase()))
            })
            .collect();
        let content = if request.method == "POST" && !request.body.is_empty() {
            let max = self.max_body_size.unwrap_or(MAX_BODY);
            base64(hash::<Sha256>(&request.body[..request.body.len().min(max)]))
        } else {
            String::new()
        };
        let auth = format!(
            "EG1-HMAC-SHA256 client_token={};access_token={};timestamp={timestamp};nonce={nonce};",
            self.client_token, self.access_token
        );
        let data = [
            request.method,
            origin.scheme(),
            &host,
            &path,
            &signed_headers,
            &content,
            &auth,
        ]
        .join("\t");
        let key = base64(hmac::<Sha256>(&self.client_secret, &timestamp));
        let signature = base64(hmac::<Sha256>(key, data));
        request.set_header("authorization", format!("{auth}signature={signature}"));
        Ok(())
    }
}
