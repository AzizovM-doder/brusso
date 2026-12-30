use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use base64::Engine as _;
use brusso_bru::{Document, Environment, PartValue};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};

use crate::{
    auth::{self, Auth, ExtraParam, Grant, Step},
    client::{Body, Options, Request},
    interpolate::interpolate,
    multipart::{self, Part, PartData},
    util::{decode, encode, hash, hex, random_bytes, Utc},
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
    #[error("the GraphQL variables are not valid JSON: {0}")]
    GraphqlVariables(String),
    #[error("choose a file for the request body")]
    MissingFile,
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

    let settings = document.settings();
    if settings.encode_url {
        encode_query(&mut url);
    }

    let mode = document.body_mode().to_string();
    let in_collection = |path: String| {
        let path = Path::new(path.trim()).to_path_buf();
        match collection {
            Some(folder) if path.is_relative() => folder.join(path),
            _ => path,
        }
    };
    let default_type = |headers: &mut Vec<(String, String)>, content_type: &str| {
        if !has_header(headers, "content-type") {
            headers.push(("content-type".to_string(), content_type.to_string()));
        }
    };
    let body = match mode.as_str() {
        "none" => None,
        "multipartForm" => {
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
                            part(PartData::File(in_collection(fill(path))));
                        }
                    }
                }
            }
            let boundary = multipart_header(&mut headers, &mut warnings);
            Some(Body::Multipart { boundary, parts })
        }
        "formUrlEncoded" => {
            let pairs: Vec<(String, String)> = document
                .key_values("body:form-urlencoded")
                .into_iter()
                .filter(|p| p.enabled)
                .map(|p| (fill(&p.name), fill(&p.value)))
                .collect();
            let encoded = url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs(pairs)
                .finish();
            default_type(&mut headers, "application/x-www-form-urlencoded");
            Some(Body::Bytes(encoded.into_bytes()))
        }
        "graphql" => {
            let query = fill(document.text_block("body:graphql").unwrap_or_default());
            let text = fill(document.text_block("body:graphql:vars").unwrap_or_default());
            let text = strip_json_comments(&text);
            let variables: serde_json::Value = if text.trim().is_empty() {
                serde_json::json!({})
            } else {
                serde_json::from_str(&text)
                    .map_err(|e| PrepareError::GraphqlVariables(e.to_string()))?
            };
            let body = serde_json::json!({ "query": query, "variables": variables });
            default_type(&mut headers, "application/json");
            Some(Body::Bytes(body.to_string().into_bytes()))
        }
        "file" => {
            let (path, content_type) = document.body_file().ok_or(PrepareError::MissingFile)?;
            let content_type = content_type.unwrap_or_else(|| "application/octet-stream".into());
            default_type(&mut headers, &content_type);
            Some(Body::File(in_collection(fill(&path))))
        }
        other => {
            let content_type = match other {
                "json" => "application/json",
                "text" => "text/plain",
                "xml" => "application/xml",
                "sparql" => "application/sparql-query",
                _ => return Err(PrepareError::UnsupportedBody(mode.clone())),
            };
            default_type(&mut headers, content_type);
            let mut text = fill(document.body(other).unwrap_or_default());
            if other == "json" {
                text = strip_json_comments(&text);
            }
            Some(Body::Bytes(text.into_bytes()))
        }
    };

    let mut value = |block: &str, key: &str| fill(document.get(block, key).unwrap_or_default());
    let mut scheme = None;
    match document.auth_mode() {
        "none" => {}
        "inherit" => warnings.push(
            "auth is inherited, but no folder or collection sets one; sent without it".to_string(),
        ),
        "basic" => {
            let pair = format!(
                "{}:{}",
                value("auth:basic", "username"),
                value("auth:basic", "password")
            );
            let encoded = base64::engine::general_purpose::STANDARD.encode(pair);
            set_header(&mut headers, "authorization", format!("Basic {encoded}"));
        }
        "bearer" => {
            let token = value("auth:bearer", "token");
            set_header(&mut headers, "authorization", format!("Bearer {token}"));
        }
        "apikey" => {
            let key = value("auth:apikey", "key");
            let secret = value("auth:apikey", "value");
            if key.is_empty() {
                warnings.push("the API key has no name; nothing was added".to_string());
            } else if value("auth:apikey", "placement") == "queryparams" {
                url.query_pairs_mut().append_pair(&key, &secret);
            } else {
                set_header(&mut headers, &key, secret);
            }
        }
        "wsse" => {
            let username = value("auth:wsse", "username");
            let password = value("auth:wsse", "password");
            set_header(&mut headers, "x-wsse", wsse(&username, &password));
        }
        "digest" => {
            scheme = Some(Auth::Digest(auth::Digest {
                username: value("auth:digest", "username"),
                password: value("auth:digest", "password"),
            }))
        }
        "ntlm" => {
            scheme = Some(Auth::Ntlm(auth::Ntlm {
                username: value("auth:ntlm", "username"),
                password: value("auth:ntlm", "password"),
                domain: value("auth:ntlm", "domain"),
            }))
        }
        "awsv4" => {
            let mut get = |key| value("auth:awsv4", key);
            scheme = Some(Auth::AwsV4(auth::AwsV4 {
                access_key_id: get("accessKeyId"),
                secret_access_key: get("secretAccessKey"),
                session_token: get("sessionToken"),
                service: get("service"),
                region: get("region"),
                profile_name: get("profileName"),
            }))
        }
        "oauth1" => {
            let mut get = |key| value("auth:oauth1", key);
            let mut private_key = get("private_key");
            let file = private_key
                .strip_prefix("@file(")
                .and_then(|p| p.strip_suffix(')'))
                .map(str::to_string);
            let private_key_is_file = file.is_some();
            if let Some(path) = file {
                private_key = in_collection(path).display().to_string();
            }
            scheme = Some(Auth::OAuth1(Box::new(auth::OAuth1 {
                consumer_key: get("consumer_key"),
                consumer_secret: get("consumer_secret"),
                access_token: get("access_token"),
                token_secret: get("token_secret"),
                callback_url: get("callback_url"),
                verifier: get("verifier"),
                signature_method: get("signature_method"),
                private_key,
                private_key_is_file,
                timestamp: get("timestamp"),
                nonce: get("nonce"),
                version: get("version"),
                realm: get("realm"),
                placement: get("placement"),
                include_body_hash: get("include_body_hash") == "true",
            })))
        }
        "akamai-edgegrid" => {
            let mut get = |key| value("auth:akamai-edgegrid", key);
            scheme = Some(Auth::EdgeGrid(Box::new(auth::EdgeGrid {
                access_token: get("access_token"),
                client_token: get("client_token"),
                client_secret: get("client_secret"),
                nonce: get("nonce"),
                timestamp: get("timestamp"),
                base_url: get("base_url"),
                headers_to_sign: get("headers_to_sign"),
                max_body_size: get("max_body_size").parse().ok(),
            })))
        }
        "oauth2" => {
            let mut get = |key| value("auth:oauth2", key);
            let grant = match get("grant_type").as_str() {
                "client_credentials" => Grant::ClientCredentials,
                "password" => Grant::Password,
                "implicit" => Grant::Implicit,
                "authorization_code" | "" => Grant::AuthorizationCode,
                other => return Err(PrepareError::UnsupportedAuth(format!("oauth2 {other}"))),
            };
            let mut config = auth::OAuth2 {
                grant,
                access_token_url: get("access_token_url"),
                refresh_token_url: get("refresh_token_url"),
                authorization_url: get("authorization_url"),
                callback_url: get("callback_url"),
                client_id: get("client_id"),
                client_secret: get("client_secret"),
                username: get("username"),
                password: get("password"),
                scope: get("scope"),
                state: get("state"),
                pkce: get("pkce") == "true",
                basic_header: get("credentials_placement") == "basic_auth_header",
                credentials_id: get("credentials_id"),
                use_id_token: get("token_source") == "id_token",
                in_url: get("token_placement") == "url",
                header_prefix: get("token_header_prefix"),
                query_key: get("token_query_key"),
                auto_fetch: get("auto_fetch_token") != "false",
                auto_refresh: get("auto_refresh_token") == "true",
                extra: Vec::new(),
            };
            // A file without the key uses the usual `Bearer`.
            if document
                .entries("auth:oauth2")
                .iter()
                .all(|e| e.key != "token_header_prefix")
            {
                config.header_prefix = "Bearer".to_string();
            }
            for (step, call) in [
                (Step::Authorization, "auth_req"),
                (Step::Token, "access_token_req"),
                (Step::Refresh, "refresh_token_req"),
            ] {
                for place in ["headers", "queryparams", "body"] {
                    let block = format!("auth:oauth2:additional_params:{call}:{place}");
                    for pair in document.key_values(&block) {
                        if pair.enabled {
                            config.extra.push(ExtraParam {
                                step,
                                place: place.to_string(),
                                name: fill(&pair.name),
                                value: fill(&pair.value),
                            });
                        }
                    }
                }
            }
            scheme = Some(Auth::OAuth2(Box::new(config)));
        }
        other => return Err(PrepareError::UnsupportedAuth(other.to_string())),
    }

    let defaults = Options::default();
    let options = Options {
        follow_redirects: settings
            .follow_redirects
            .unwrap_or(defaults.follow_redirects),
        max_redirects: settings.max_redirects.unwrap_or(defaults.max_redirects),
        timeout: settings
            .timeout_ms
            .filter(|ms| *ms > 0)
            .map(Duration::from_millis),
        forward_authorization: settings
            .forward_authorization
            .unwrap_or(defaults.forward_authorization),
    };

    Ok(Prepared {
        request: Request {
            method,
            url: url.into(),
            headers,
            body,
            auth: scheme,
            options,
        },
        unresolved,
        warnings,
    })
}

/// `X-WSSE` as Bruno builds it.
fn wsse(username: &str, password: &str) -> String {
    let created = Utc::now().iso();
    let nonce = hex(random_bytes::<16>());
    let digest = hex(hash::<sha1::Sha1>(format!("{nonce}{created}{password}")));
    format!(
        "UsernameToken Username=\"{username}\", PasswordDigest=\"{}\", Nonce=\"{nonce}\", \
         Created=\"{created}\"",
        crate::util::base64(digest)
    )
}

/// The `encodeUrl` setting: query values are percent-encoded strictly.
fn encode_query(url: &mut url::Url) {
    let Some(query) = url.query() else { return };
    let query = query
        .split('&')
        .map(|pair| match pair.split_once('=') {
            Some((name, value)) => format!("{name}={}", encode(&decode(value))),
            None => pair.to_string(),
        })
        .collect::<Vec<_>>()
        .join("&");
    url.set_query(Some(&query));
}

/// Removes `//` and `/* */` comments, which Bruno allows in JSON bodies.
pub fn strip_json_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut quoted = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' if quoted => {
                out.push(c);
                out.extend(chars.next());
            }
            '"' => {
                quoted = !quoted;
                out.push(c);
            }
            '/' if !quoted && chars.peek() == Some(&'/') => {
                while chars.peek().is_some_and(|c| *c != '\n') {
                    chars.next();
                }
            }
            '/' if !quoted && chars.peek() == Some(&'*') => {
                chars.next();
                let mut star = false;
                for c in chars.by_ref() {
                    if star && c == '/' {
                        break;
                    }
                    star = c == '*';
                }
                out.push(' ');
            }
            _ => out.push(c),
        }
    }
    out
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
