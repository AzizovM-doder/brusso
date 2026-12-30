//! HTTP Digest access authentication (RFC 7616).

use md5::Md5;
use sha2::Sha256;

use crate::util::{hash, hex, random_bytes};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Digest {
    pub username: String,
    pub password: String,
}

/// `name=value, name="quoted, value"` pairs of a challenge.
fn parameters(text: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches([' ', ',', '\t']);
        let Some((name, after)) = rest.split_once('=') else {
            return found;
        };
        let after = after.trim_start();
        let (value, tail) = match after.strip_prefix('"') {
            Some(quoted) => {
                let mut value = String::new();
                let mut escaped = false;
                let mut end = quoted.len();
                for (i, c) in quoted.char_indices() {
                    match c {
                        '\\' if !escaped => escaped = true,
                        '"' if !escaped => {
                            end = i + 1;
                            break;
                        }
                        _ => {
                            escaped = false;
                            value.push(c);
                        }
                    }
                }
                (value, &quoted[end..])
            }
            None => {
                let end = after.find(',').unwrap_or(after.len());
                (after[..end].trim().to_string(), &after[end..])
            }
        };
        found.push((name.trim().to_ascii_lowercase(), value));
        rest = tail;
    }
}

impl Digest {
    /// The `Authorization` value answering a `WWW-Authenticate` header, or
    /// `None` if it is not a digest challenge we can answer.
    pub fn answer(&self, challenge: &str, method: &str, uri: &str) -> Option<String> {
        self.answer_with(challenge, method, uri, &hex(random_bytes::<8>()))
    }

    fn answer_with(
        &self,
        challenge: &str,
        method: &str,
        uri: &str,
        cnonce: &str,
    ) -> Option<String> {
        let challenge = challenge.trim_start();
        let (scheme, rest) = challenge.split_once(' ')?;
        if !scheme.eq_ignore_ascii_case("digest") {
            return None;
        }
        let params = parameters(rest);
        let get = |name: &str| {
            params
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.as_str())
        };
        let realm = get("realm").unwrap_or_default();
        let nonce = get("nonce")?;
        let algorithm = get("algorithm").unwrap_or("MD5");
        let upper = algorithm.to_ascii_uppercase();
        let h = |text: String| match upper.trim_end_matches("-SESS") {
            "MD5" => Some(hex(hash::<Md5>(text))),
            "SHA-256" => Some(hex(hash::<Sha256>(text))),
            _ => None,
        };
        let qop = match get("qop") {
            None => None,
            // `auth-int` is not offered.
            Some(list) => Some(list.split(',').map(str::trim).find(|q| *q == "auth")?),
        };

        let mut a1 = h(format!("{}:{realm}:{}", self.username, self.password))?;
        if upper.ends_with("-SESS") {
            a1 = h(format!("{a1}:{nonce}:{cnonce}"))?;
        }
        let a2 = h(format!("{method}:{uri}"))?;
        let nc = "00000001";
        let response = match qop {
            Some(qop) => h(format!("{a1}:{nonce}:{nc}:{cnonce}:{qop}:{a2}"))?,
            None => h(format!("{a1}:{nonce}:{a2}"))?,
        };

        let quote = |text: &str| text.replace('\\', "\\\\").replace('"', "\\\"");
        let mut value = format!(
            "Digest username=\"{}\", realm=\"{}\", nonce=\"{}\", uri=\"{}\", response=\"{response}\"",
            quote(&self.username),
            quote(realm),
            quote(nonce),
            quote(uri),
        );
        if get("algorithm").is_some() {
            value.push_str(&format!(", algorithm={algorithm}"));
        }
        if let Some(qop) = qop {
            value.push_str(&format!(", qop={qop}, nc={nc}, cnonce=\"{cnonce}\""));
        }
        if let Some(opaque) = get("opaque") {
            value.push_str(&format!(", opaque=\"{}\"", quote(opaque)));
        }
        Some(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc_2617_example() {
        let digest = Digest {
            username: "Mufasa".into(),
            password: "Circle Of Life".into(),
        };
        let challenge = "Digest realm=\"testrealm@host.com\", qop=\"auth,auth-int\", \
                         nonce=\"dcd98b7102dd2f0e8b11d0f600bfb0c093\", \
                         opaque=\"5ccc069c403ebaf9f0171e9517f40e41\"";
        let value = digest
            .answer_with(challenge, "GET", "/dir/index.html", "0a4f113b")
            .unwrap();
        assert!(value.contains("response=\"6629fae49393a05397450978507c4ef1\""));
        assert!(value.contains("opaque=\"5ccc069c403ebaf9f0171e9517f40e41\""));
    }
}
