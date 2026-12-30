//! OAuth 1.0a request signing (RFC 5849).

use std::path::Path;

use rsa::pkcs1::DecodeRsaPrivateKey as _;
use rsa::pkcs8::DecodePrivateKey as _;
use rsa::{Pkcs1v15Sign, RsaPrivateKey};
use sha1::Sha1;
use sha2::{Sha256, Sha512};

use super::Outgoing;
use crate::util::{base64, encode, hash, hex, hmac, query_pairs, random_bytes, unix_seconds};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OAuth1 {
    pub consumer_key: String,
    pub consumer_secret: String,
    pub access_token: String,
    pub token_secret: String,
    pub callback_url: String,
    pub verifier: String,
    /// `HMAC-SHA1` when empty.
    pub signature_method: String,
    /// PEM text, or the path of a PEM file when `private_key_is_file`.
    pub private_key: String,
    pub private_key_is_file: bool,
    pub timestamp: String,
    pub nonce: String,
    pub version: String,
    pub realm: String,
    /// `header` (default), `query` or `body`.
    pub placement: String,
    pub include_body_hash: bool,
}

const FORM: &str = "application/x-www-form-urlencoded";

fn form_pairs(body: &[u8]) -> Vec<(String, String)> {
    url::form_urlencoded::parse(body).into_owned().collect()
}

impl OAuth1 {
    fn rsa_key(&self) -> Result<RsaPrivateKey, String> {
        let pem = if self.private_key_is_file {
            std::fs::read_to_string(Path::new(&self.private_key))
                .map_err(|e| format!("cannot read the OAuth 1 private key: {e}"))?
        } else {
            self.private_key.clone()
        };
        let pem = pem.trim();
        RsaPrivateKey::from_pkcs8_pem(pem)
            .ok()
            .or_else(|| RsaPrivateKey::from_pkcs1_pem(pem).ok())
            .ok_or_else(|| "the OAuth 1 private key is not a PEM RSA key".to_string())
    }

    fn signature(&self, base: &str) -> Result<String, String> {
        let key = format!(
            "{}&{}",
            encode(&self.consumer_secret),
            encode(&self.token_secret)
        );
        let rsa = |scheme: Pkcs1v15Sign, digest: Vec<u8>| {
            self.rsa_key()?
                .sign_with_rng(&mut rand::thread_rng(), scheme, &digest)
                .map(base64)
                .map_err(|e| format!("RSA signing failed: {e}"))
        };
        match self.method_name() {
            "HMAC-SHA1" => Ok(base64(hmac::<Sha1>(key, base))),
            "HMAC-SHA256" => Ok(base64(hmac::<Sha256>(key, base))),
            "HMAC-SHA512" => Ok(base64(hmac::<Sha512>(key, base))),
            "PLAINTEXT" => Ok(key),
            "RSA-SHA1" => rsa(Pkcs1v15Sign::new::<Sha1>(), hash::<Sha1>(base)),
            "RSA-SHA256" => rsa(Pkcs1v15Sign::new::<Sha256>(), hash::<Sha256>(base)),
            "RSA-SHA512" => rsa(Pkcs1v15Sign::new::<Sha512>(), hash::<Sha512>(base)),
            other => Err(format!("unknown OAuth 1 signature method `{other}`")),
        }
    }

    fn method_name(&self) -> &str {
        match self.signature_method.as_str() {
            "" => "HMAC-SHA1",
            name => name,
        }
    }

    pub(super) fn sign(&self, request: &mut Outgoing<'_>) -> Result<(), String> {
        let is_form = request
            .header("content-type")
            .is_some_and(|t| t.trim().to_ascii_lowercase().starts_with(FORM));
        let or = |value: &str, fallback: String| {
            if value.is_empty() {
                fallback
            } else {
                value.to_string()
            }
        };

        let mut oauth: Vec<(String, String)> = Vec::new();
        let mut add = |name: &str, value: String| {
            if !value.is_empty() {
                oauth.push((name.to_string(), value));
            }
        };
        add("oauth_consumer_key", self.consumer_key.clone());
        add("oauth_token", self.access_token.clone());
        add("oauth_signature_method", self.method_name().to_string());
        add(
            "oauth_timestamp",
            or(&self.timestamp, unix_seconds().to_string()),
        );
        add("oauth_nonce", or(&self.nonce, hex(random_bytes::<16>())));
        add("oauth_version", or(&self.version, "1.0".to_string()));
        add("oauth_callback", self.callback_url.clone());
        add("oauth_verifier", self.verifier.clone());
        if self.include_body_hash && !is_form {
            add("oauth_body_hash", base64(hash::<Sha1>(&*request.body)));
        }

        let mut all = oauth.clone();
        all.extend(query_pairs(request.url));
        if is_form {
            all.extend(form_pairs(request.body));
        }
        let mut all: Vec<(String, String)> =
            all.iter().map(|(n, v)| (encode(n), encode(v))).collect();
        all.sort();
        let joined = all
            .iter()
            .map(|(n, v)| format!("{n}={v}"))
            .collect::<Vec<_>>()
            .join("&");
        let mut plain = request.url.clone();
        plain.set_query(None);
        plain.set_fragment(None);
        let base = format!(
            "{}&{}&{}",
            request.method,
            encode(plain.as_str()),
            encode(&joined)
        );
        oauth.push(("oauth_signature".to_string(), self.signature(&base)?));

        match self.placement.as_str() {
            "query" => {
                request.url.query_pairs_mut().extend_pairs(&oauth);
            }
            "body" => {
                let mut form = url::form_urlencoded::Serializer::new(String::new());
                if is_form {
                    form.extend_pairs(form_pairs(request.body));
                } else if !request.body.is_empty() {
                    return Err("OAuth 1 in the body needs a form-urlencoded body".to_string());
                }
                form.extend_pairs(&oauth);
                *request.body = form.finish().into_bytes();
                request.set_header("content-type", FORM.to_string());
            }
            _ => {
                let mut parts = Vec::new();
                if !self.realm.is_empty() {
                    parts.push(format!("realm=\"{}\"", self.realm.replace('"', "\\\"")));
                }
                parts.extend(
                    oauth
                        .iter()
                        .map(|(n, v)| format!("{}=\"{}\"", encode(n), encode(v))),
                );
                request.set_header("authorization", format!("OAuth {}", parts.join(", ")));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Appendix A of OAuth Core 1.0a.
    #[test]
    fn oauth_core_example() {
        let oauth = OAuth1 {
            consumer_key: "dpf43f3p2l4k3l03".into(),
            consumer_secret: "kd94hf93k423kf44".into(),
            access_token: "nnch734d00sl2jdk".into(),
            token_secret: "pfkkdhi9sl3r4s00".into(),
            nonce: "kllo9940pd9333jh".into(),
            timestamp: "1191242096".into(),
            ..OAuth1::default()
        };
        let mut url =
            url::Url::parse("http://photos.example.net/photos?file=vacation.jpg&size=original")
                .unwrap();
        let (mut headers, mut body) = (Vec::new(), Vec::new());
        let mut request = Outgoing {
            method: "GET",
            url: &mut url,
            headers: &mut headers,
            body: &mut body,
        };
        oauth.sign(&mut request).unwrap();
        let header = request.header("authorization").unwrap();
        assert!(
            header.contains("oauth_signature=\"tR3%2BTy81lMeYAr%2FFid0kMTYa%2FWM%3D\""),
            "{header}"
        );
    }
}
