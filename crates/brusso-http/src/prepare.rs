use std::collections::BTreeSet;

use base64::Engine as _;
use brusso_bru::{Document, Environment};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};

use crate::{client::Request, interpolate::interpolate, Variables};

/// Everything but the unreserved characters, so a value stays one segment.
const PATH_VALUE: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PrepareError {
    #[error("the file is not an HTTP request")]
    NotARequest,
    #[error("the request has no URL")]
    MissingUrl,
    #[error("invalid URL `{url}`: {reason}")]
    Url { url: String, reason: String },
    #[error("body mode `{0}` is not supported yet")]
    UnsupportedBody(String),
    #[error("auth mode `{0}` is not supported yet")]
    UnsupportedAuth(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prepared {
    pub request: Request,
    /// Placeholders that no variable filled.
    pub unresolved: BTreeSet<String>,
    /// Things that differ from what the file asks for.
    pub warnings: Vec<String>,
}

/// The variables a request sees: the active environment, overridden by the
/// request's own `vars:pre-request`.
pub fn variables(document: &Document, environment: Option<&Environment>) -> Variables {
    let env = environment.into_iter().flat_map(|e| e.variables.clone());
    env.chain(document.request_vars())
        .filter(|var| var.enabled)
        .map(|var| (var.name, var.value))
        .collect()
}

/// Builds the request described by `document`.
///
/// The URL is taken as written: Bruno keeps its query string in step with
/// `params:query`, so those are only added when the URL has no query.
pub fn prepare(document: &Document, variables: &Variables) -> Result<Prepared, PrepareError> {
    let mut unresolved = BTreeSet::new();
    let mut warnings = Vec::new();
    let mut fill = |text: &str| {
        let result = interpolate(text, variables);
        unresolved.extend(result.unresolved);
        result.text
    };

    let method = document.method().ok_or(PrepareError::NotARequest)?;
    let raw_url = fill(document.url().ok_or(PrepareError::MissingUrl)?);
    if raw_url.trim().is_empty() {
        return Err(PrepareError::MissingUrl);
    }

    let path_params: Vec<(String, String)> = document
        .path_params()
        .into_iter()
        .filter(|p| p.enabled)
        .map(|p| (p.name, fill(&p.value)))
        .collect();
    let mut url = parse_url(&raw_url, &path_params)?;
    if url.query().is_none() {
        let query: Vec<(String, String)> = document
            .query_params()
            .into_iter()
            .filter(|p| p.enabled)
            .map(|p| (fill(&p.name), fill(&p.value)))
            .collect();
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
    }

    let mut headers: Vec<(String, String)> = document
        .headers()
        .into_iter()
        .filter(|h| h.enabled && !h.name.is_empty())
        .map(|h| (fill(&h.name), fill(&h.value)))
        .collect();

    let mode = document.body_mode().to_string();
    let content_type = match mode.as_str() {
        "none" => None,
        "json" => Some("application/json"),
        "text" => Some("text/plain"),
        "xml" => Some("application/xml"),
        _ => return Err(PrepareError::UnsupportedBody(mode)),
    };
    let body = content_type.map(|content_type| {
        if !has_header(&headers, "content-type") {
            headers.push(("content-type".to_string(), content_type.to_string()));
        }
        fill(document.body(&mode).unwrap_or_default()).into_bytes()
    });

    let auth = |block: &str, key: &str| document.get(block, key).unwrap_or_default();
    match document.auth_mode() {
        "none" => {}
        "inherit" => warnings.push(
            "auth is inherited from the folder or collection, which is not loaded yet; \
             sent without it"
                .to_string(),
        ),
        "basic" => {
            let pair = format!(
                "{}:{}",
                fill(auth("auth:basic", "username")),
                fill(auth("auth:basic", "password"))
            );
            let encoded = base64::engine::general_purpose::STANDARD.encode(pair);
            set_header(&mut headers, "authorization", format!("Basic {encoded}"));
        }
        "bearer" => {
            let token = fill(auth("auth:bearer", "token"));
            set_header(&mut headers, "authorization", format!("Bearer {token}"));
        }
        "apikey" => {
            let key = fill(auth("auth:apikey", "key"));
            let value = fill(auth("auth:apikey", "value"));
            if key.is_empty() {
                warnings.push("the API key has no name; nothing was added".to_string());
            } else if auth("auth:apikey", "placement") == "queryparams" {
                url.query_pairs_mut().append_pair(&key, &value);
            } else {
                set_header(&mut headers, &key, value);
            }
        }
        other => return Err(PrepareError::UnsupportedAuth(other.to_string())),
    }

    Ok(Prepared {
        request: Request {
            method,
            url: url.into(),
            headers,
            body,
        },
        unresolved,
        warnings,
    })
}

/// Adds `http://` when there is no scheme and fills `:name` path segments.
fn parse_url(raw: &str, path_params: &[(String, String)]) -> Result<url::Url, PrepareError> {
    let raw = raw.trim();
    let with_scheme = if raw.contains("://") {
        raw.to_string()
    } else {
        format!("http://{raw}")
    };
    let fail = |reason: String| PrepareError::Url {
        url: raw.to_string(),
        reason,
    };
    let mut url = url::Url::parse(&with_scheme).map_err(|e| fail(e.to_string()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(fail("only http and https are supported".to_string()));
    }

    let value_of = |segment: &str| {
        let name = segment.strip_prefix(':')?;
        path_params.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    };
    if url.path().split('/').any(|s| value_of(s).is_some()) {
        let path = url
            .path()
            .split('/')
            .map(|segment| match value_of(segment) {
                Some(value) => utf8_percent_encode(value, PATH_VALUE).to_string(),
                None => segment.to_string(),
            })
            .collect::<Vec<_>>()
            .join("/");
        url.set_path(&path);
    }
    Ok(url)
}

fn has_header(headers: &[(String, String)], name: &str) -> bool {
    headers.iter().any(|(n, _)| n.eq_ignore_ascii_case(name))
}

/// Replaces every header called `name`.
fn set_header(headers: &mut Vec<(String, String)>, name: &str, value: String) {
    headers.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
    headers.push((name.to_string(), value));
}
