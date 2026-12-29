use std::collections::BTreeSet;
use std::path::Path;

use base64::Engine as _;
use brusso_bru::{Document, Environment, PartValue};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};

use crate::{
    client::{Body, Request},
    interpolate::interpolate,
    multipart::{self, Part, PartData},
    Variables,
};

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

/// [`prepare_in`] without a collection folder: relative file paths are read
/// from the current directory.
pub fn prepare(document: &Document, variables: &Variables) -> Result<Prepared, PrepareError> {
    prepare_in(document, variables, None)
}

/// Builds the request described by `document`. Relative file paths start at
/// `collection`, the folder that holds `bruno.json`.
///
/// The URL is taken as written: Bruno keeps its query string in step with
/// `params:query`, so those are only added when the URL has no query.
pub fn prepare_in(
    document: &Document,
    variables: &Variables,
    collection: Option<&Path>,
) -> Result<Prepared, PrepareError> {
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
    let body = if mode == "multipartForm" {
        // As in Bruno, variables fill values and file paths, not names.
        let mut parts = Vec::new();
        for field in document.multipart_fields() {
            if !field.enabled {
                continue;
            }
            let mut part = |data| {
                parts.push(Part {
                    name: field.name.clone(),
                    content_type: field.content_type.clone(),
                    data,
                })
            };
            match &field.value {
                PartValue::Text(text) => part(PartData::Text(fill(text))),
                PartValue::Files(paths) => {
                    for path in paths {
                        let path = fill(path);
                        let path = Path::new(path.trim());
                        part(PartData::File(match collection {
                            Some(folder) if path.is_relative() => folder.join(path),
                            _ => path.to_path_buf(),
                        }));
                    }
                }
            }
        }
        let boundary = multipart_header(&mut headers, &mut warnings);
        Some(Body::Multipart { boundary, parts })
    } else {
        let content_type = match mode.as_str() {
            "none" => None,
            "json" => Some("application/json"),
            "text" => Some("text/plain"),
            "xml" => Some("application/xml"),
            _ => return Err(PrepareError::UnsupportedBody(mode)),
        };
        content_type.map(|content_type| {
            if !has_header(&headers, "content-type") {
                headers.push(("content-type".to_string(), content_type.to_string()));
            }
            Body::Bytes(fill(document.body(&mode).unwrap_or_default()).into_bytes())
        })
    };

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

/// Makes `content-type` name the boundary of a multipart body and returns it.
fn multipart_header(headers: &mut Vec<(String, String)>, warnings: &mut Vec<String>) -> String {
    let boundary = multipart::boundary();
    let own = format!("multipart/form-data; boundary={boundary}");
    let found = headers
        .iter_mut()
        .find(|(n, _)| n.eq_ignore_ascii_case("content-type"));
    let Some((_, value)) = found else {
        headers.push(("content-type".to_string(), own));
        return boundary;
    };
    if !value.trim().to_ascii_lowercase().starts_with("multipart/") {
        warnings.push(format!(
            "the content-type `{value}` does not fit a multipart body; \
             multipart/form-data was sent instead"
        ));
        set_header(headers, "content-type", own);
        return boundary;
    }
    let given = value.split(';').skip(1).find_map(|parameter| {
        let (name, value) = parameter.split_once('=')?;
        let value = value.trim().trim_matches('"');
        (name.trim().eq_ignore_ascii_case("boundary") && !value.is_empty())
            .then(|| value.to_string())
    });
    match given {
        Some(given) => given,
        None => {
            value.push_str(&format!("; boundary={boundary}"));
            boundary
        }
    }
}

fn has_header(headers: &[(String, String)], name: &str) -> bool {
    headers.iter().any(|(n, _)| n.eq_ignore_ascii_case(name))
}

/// Replaces every header called `name`.
fn set_header(headers: &mut Vec<(String, String)>, name: &str, value: String) {
    headers.retain(|(n, _)| !n.eq_ignore_ascii_case(name));
    headers.push((name.to_string(), value));
}
