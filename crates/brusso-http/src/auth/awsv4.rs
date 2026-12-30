//! AWS Signature Version 4.

use sha2::Sha256;

use super::Outgoing;
use crate::util::{encode, hash, hex, hmac, query_pairs, Utc};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AwsV4 {
    pub access_key_id: String,
    pub secret_access_key: String,
    pub session_token: String,
    pub service: String,
    pub region: String,
    /// Read the keys from `~/.aws/credentials` when none are written.
    pub profile_name: String,
}

/// `key = value` of one profile in an AWS credentials file.
fn profile(text: &str, name: &str, key: &str) -> Option<String> {
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if let Some(section) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            inside = section.trim().trim_start_matches("profile ") == name;
        } else if inside {
            if let Some((n, v)) = line.split_once('=') {
                if n.trim().eq_ignore_ascii_case(key) {
                    return Some(v.trim().to_string());
                }
            }
        }
    }
    None
}

impl AwsV4 {
    fn with_credentials(&self) -> Result<Self, String> {
        let mut keys = self.clone();
        if !keys.access_key_id.is_empty() || keys.profile_name.is_empty() {
            return Ok(keys);
        }
        let path = std::env::var_os("AWS_SHARED_CREDENTIALS_FILE")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
                Some(std::path::Path::new(&home).join(".aws/credentials"))
            })
            .ok_or("no AWS credentials file")?;
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let get = |key| profile(&text, &self.profile_name, key);
        keys.access_key_id = get("aws_access_key_id")
            .ok_or_else(|| format!("AWS profile `{}` has no keys", self.profile_name))?;
        keys.secret_access_key = get("aws_secret_access_key").unwrap_or_default();
        keys.session_token = get("aws_session_token").unwrap_or_default();
        Ok(keys)
    }

    pub(super) fn sign(&self, request: &mut Outgoing<'_>, now: &Utc) -> Result<(), String> {
        let keys = self.with_credentials()?;
        let service = if keys.service.is_empty() {
            "execute-api"
        } else {
            &keys.service
        };
        let region = if keys.region.is_empty() {
            "us-east-1"
        } else {
            &keys.region
        };
        let amz_date = now.compact();
        let date = &amz_date[..8];
        let payload = hex(hash::<Sha256>(&*request.body));

        request.set_header("x-amz-date", amz_date.clone());
        if !keys.session_token.is_empty() {
            request.set_header("x-amz-security-token", keys.session_token.clone());
        }
        if service == "s3" {
            request.set_header("x-amz-content-sha256", payload.clone());
        }

        let mut signed: Vec<(String, String)> = vec![("host".into(), request.host())];
        for (name, value) in request.headers.iter() {
            let name = name.to_ascii_lowercase();
            if name == "content-type" || name.starts_with("x-amz-") {
                let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
                signed.push((name, value));
            }
        }
        signed.sort();
        let names = signed
            .iter()
            .map(|(n, _)| n.as_str())
            .collect::<Vec<_>>()
            .join(";");
        let canonical_headers: String = signed.iter().map(|(n, v)| format!("{n}:{v}\n")).collect();

        // S3 signs the path as sent; every other service encodes it again.
        let path = request.url.path();
        let path = if service == "s3" {
            path.to_string()
        } else {
            path.split('/').map(encode).collect::<Vec<_>>().join("/")
        };
        let mut query: Vec<(String, String)> = query_pairs(request.url)
            .iter()
            .map(|(n, v)| (encode(n), encode(v)))
            .collect();
        query.sort();
        let query = query
            .iter()
            .map(|(n, v)| format!("{n}={v}"))
            .collect::<Vec<_>>()
            .join("&");

        let canonical = format!(
            "{}\n{path}\n{query}\n{canonical_headers}\n{names}\n{payload}",
            request.method
        );
        let scope = format!("{date}/{region}/{service}/aws4_request");
        let to_sign = format!(
            "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
            hex(hash::<Sha256>(canonical))
        );
        let mut key = hmac::<Sha256>(format!("AWS4{}", keys.secret_access_key), date);
        for part in [region, service, "aws4_request"] {
            key = hmac::<Sha256>(key, part);
        }
        let signature = hex(hmac::<Sha256>(key, to_sign));
        request.set_header(
            "authorization",
            format!(
                "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={names}, \
                 Signature={signature}",
                keys.access_key_id
            ),
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The example in the AWS General Reference.
    #[test]
    fn iam_list_users_example() {
        let aws = AwsV4 {
            access_key_id: "AKIDEXAMPLE".into(),
            secret_access_key: "wJalrXUtnFEMI/K7MDENG+bPxRfiCYEXAMPLEKEY".into(),
            service: "iam".into(),
            region: "us-east-1".into(),
            ..AwsV4::default()
        };
        let mut url =
            url::Url::parse("https://iam.amazonaws.com/?Action=ListUsers&Version=2010-05-08")
                .unwrap();
        let mut headers = vec![(
            "content-type".to_string(),
            "application/x-www-form-urlencoded; charset=utf-8".to_string(),
        )];
        let mut body = Vec::new();
        let mut request = Outgoing {
            method: "GET",
            url: &mut url,
            headers: &mut headers,
            body: &mut body,
        };
        aws.sign(&mut request, &Utc::from_unix(1_440_938_160, 0))
            .unwrap();
        assert!(request.header("authorization").unwrap().ends_with(
            "Signature=5d672d79c15b13162d9279b0855cfba6789a8edb4c82c400e06b5924a6f2b5d7"
        ));
    }
}
