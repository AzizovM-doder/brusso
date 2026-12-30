//! Postman collections (v2.0 and v2.1) and environments.

use std::fs;
use std::path::Path;

use brusso_bru::{Document, KeyValue, MultipartField, PartValue};
use serde_json::{json, Map, Value};

use super::{blank, blank_request, row, scripts, set_auth, text_of, Collection, Environment, Node};
use crate::collection::{self, read_document};
use crate::draft::{self, MultipartRow};

#[derive(Default)]
struct Report {
    examples: usize,
    postman_calls: usize,
    other: Vec<String>,
}

impl Report {
    fn warnings(self) -> Vec<String> {
        let mut warnings = self.other;
        if self.examples > 0 {
            warnings.push(format!(
                "saved response examples left out: {}",
                self.examples
            ));
        }
        if self.postman_calls > 0 {
            warnings.push(format!(
                "{} scripts still call `pm.`, which Brusso does not have",
                self.postman_calls
            ));
        }
        warnings
    }
}

fn str_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn field(value: &Value, key: &str) -> String {
    value.get(key).map(text_of).unwrap_or_default()
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn enabled(value: &Value) -> bool {
    value.get("disabled").and_then(Value::as_bool) != Some(true)
}

/// A variable name Brusso can use inside `{{…}}` and as a key.
fn variable_name(name: &str) -> String {
    name.trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '_' | '-' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// `key`/`value` pairs, skipping the empty ones Postman leaves behind.
fn pairs(items: &[Value]) -> Vec<KeyValue> {
    items
        .iter()
        .map(|item| row(field(item, "key"), field(item, "value"), enabled(item)))
        .filter(|pair| !pair.name.is_empty())
        .collect()
}

pub(super) fn import(value: &Value) -> Result<Collection, String> {
    let info = value.get("info").ok_or("the collection has no info")?;
    let schema = str_of(info, "schema");
    if !schema.is_empty() && !schema.contains("v2.") {
        return Err("only Postman collection formats v2.0 and v2.1 are supported".to_string());
    }
    let mut report = Report::default();
    let mut settings = blank();
    let variables: Vec<KeyValue> = list(value, "variable")
        .iter()
        .map(|v| {
            row(
                variable_name(&field(v, "key")),
                field(v, "value"),
                enabled(v),
            )
        })
        .filter(|v| !v.name.is_empty())
        .collect();
    if !variables.is_empty() {
        draft::set_rows(&mut settings, "vars:pre-request", &variables);
    }
    if let Some(auth) = value.get("auth") {
        auth_of(&mut settings, false, auth, &mut report);
    }
    events(&mut settings, value, &mut report);
    docs(&mut settings, info);
    let items = items(list(value, "item"), 0, &mut report);
    Ok(Collection {
        name: field(info, "name"),
        settings,
        items,
        environments: Vec::new(),
        warnings: report.warnings(),
    })
}

fn items(source: &[Value], depth: usize, report: &mut Report) -> Vec<Node> {
    let mut nodes = Vec::new();
    for (index, item) in source.iter().enumerate() {
        let mut name = field(item, "name");
        if name.trim().is_empty() {
            name = format!("Item {}", index + 1);
        }
        match item.get("request") {
            Some(request) => nodes.push(Node::Request {
                doc: request_of(&name, item, request, report),
                name,
            }),
            None => {
                let mut settings = blank();
                if let Some(auth) = item.get("auth") {
                    auth_of(&mut settings, false, auth, report);
                }
                events(&mut settings, item, report);
                docs(&mut settings, item);
                let children = list(item, "item");
                if depth >= super::MAX_DEPTH - 1 {
                    nodes.extend(items(children, depth, report));
                    continue;
                }
                nodes.push(Node::Folder {
                    name,
                    settings,
                    items: items(children, depth + 1, report),
                });
            }
        }
    }
    nodes
}

fn docs(doc: &mut Document, holder: &Value) {
    let text = match holder.get("description") {
        Some(Value::Object(map)) => map.get("content").map(text_of).unwrap_or_default(),
        Some(value) => text_of(value),
        None => String::new(),
    };
    if !text.trim().is_empty() {
        draft::set_text(doc, "docs", text.trim_end());
    }
}

fn events(doc: &mut Document, holder: &Value, report: &mut Report) {
    for event in list(holder, "event") {
        let block = match str_of(event, "listen") {
            "prerequest" => "script:pre-request",
            "test" => "tests",
            _ => continue,
        };
        let exec = event.pointer("/script/exec");
        let source = match exec {
            Some(Value::Array(lines)) => lines.iter().map(text_of).collect::<Vec<_>>().join("\n"),
            Some(value) => text_of(value),
            None => continue,
        };
        if source.trim().is_empty() {
            continue;
        }
        let translated = scripts::from_postman(&source.replace("\r\n", "\n"));
        if scripts::uses_postman(&translated) {
            report.postman_calls += 1;
        }
        draft::set_text(doc, block, translated.trim_end());
    }
}

/// The URL as typed, or rebuilt from its parts.
fn url_of(url: &Value) -> String {
    if let Value::String(url) = url {
        return url.clone();
    }
    let raw = str_of(url, "raw");
    if !raw.is_empty() {
        return raw.split('#').next().unwrap_or_default().to_string();
    }
    let joined = |key: &str, by: &str| match url.get(key) {
        Some(Value::Array(parts)) => parts.iter().map(text_of).collect::<Vec<_>>().join(by),
        Some(value) => text_of(value),
        None => String::new(),
    };
    let mut out = String::new();
    let host = joined("host", ".");
    if let Some(protocol) = url.get("protocol").map(text_of) {
        out.push_str(&protocol);
        out.push_str("://");
    }
    out.push_str(&host);
    let port = field(url, "port");
    if !port.is_empty() {
        out.push(':');
        out.push_str(&port);
    }
    let path = joined("path", "/");
    if !path.is_empty() {
        out.push('/');
        out.push_str(path.trim_start_matches('/'));
    }
    let query: Vec<String> = pairs(list(url, "query"))
        .into_iter()
        .filter(|q| q.enabled)
        .map(|q| format!("{}={}", q.name, q.value))
        .collect();
    if !query.is_empty() {
        out.push('?');
        out.push_str(&query.join("&"));
    }
    out
}

/// Postman writes headers as objects or as `Name: value` lines.
fn headers_of(request: &Value) -> Vec<KeyValue> {
    let line = |text: &str| {
        let (name, value) = text.split_once(':').unwrap_or((text, ""));
        row(name.trim(), value.trim(), true)
    };
    let headers: Vec<KeyValue> = match request.get("header") {
        Some(Value::String(lines)) => lines.lines().map(line).collect(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::String(text) => line(text),
                item => row(field(item, "key"), field(item, "value"), enabled(item)),
            })
            .collect(),
        _ => Vec::new(),
    };
    headers.into_iter().filter(|h| !h.name.is_empty()).collect()
}

fn request_of(name: &str, item: &Value, request: &Value, report: &mut Report) -> Document {
    let mut doc = blank_request(name);
    // A request may be just its URL.
    if let Value::String(url) = request {
        draft::set_url(&mut doc, url);
        return doc;
    }
    let method = str_of(request, "method").trim().to_uppercase();
    if !method.is_empty() {
        draft::set_method(&mut doc, &method);
    }
    let url = request.get("url").cloned().unwrap_or_default();
    draft::set_url(&mut doc, &url_of(&url));
    let query = pairs(list(&url, "query"));
    if !query.is_empty() {
        draft::set_rows(&mut doc, "params:query", &query);
    }
    let path = pairs(list(&url, "variable"));
    if !path.is_empty() {
        draft::set_rows(&mut doc, "params:path", &path);
    }
    let headers = headers_of(request);
    if !headers.is_empty() {
        draft::set_rows(&mut doc, "headers", &headers);
    }
    body_of(&mut doc, request, &headers);
    if let Some(auth) = request.get("auth") {
        auth_of(&mut doc, true, auth, report);
    }
    events(&mut doc, item, report);
    docs(&mut doc, request);
    settings_of(&mut doc, item);
    report.examples += list(item, "response").len();
    doc
}

fn settings_of(doc: &mut Document, item: &Value) {
    let behavior = item
        .get("protocolProfileBehavior")
        .cloned()
        .unwrap_or_default();
    // Postman drops `Authorization` on a redirect to another host unless told
    // otherwise.
    let forward = behavior
        .get("followAuthorizationHeader")
        .and_then(Value::as_bool)
        == Some(true);
    draft::set_field(
        doc,
        "settings",
        "forwardAuthorizationHeader",
        &forward.to_string(),
    );
    if behavior.get("disableUrlEncoding").and_then(Value::as_bool) == Some(true) {
        draft::set_field(doc, "settings", "encodeUrl", "false");
    }
    if let Some(follow) = behavior.get("followRedirects").and_then(Value::as_bool) {
        draft::set_field(doc, "settings", "followRedirects", &follow.to_string());
    }
    if let Some(max) = behavior.get("maxRedirects").and_then(Value::as_u64) {
        draft::set_field(doc, "settings", "maxRedirects", &max.to_string());
    }
}

fn body_of(doc: &mut Document, request: &Value, headers: &[KeyValue]) {
    let Some(body) = request.get("body") else {
        return;
    };
    match str_of(body, "mode") {
        "raw" => {
            let text = str_of(body, "raw").replace("\r\n", "\n");
            let language = body
                .pointer("/options/raw/language")
                .and_then(Value::as_str);
            let content_type = headers
                .iter()
                .find(|h| h.enabled && h.name.eq_ignore_ascii_case("content-type"))
                .map(|h| h.value.to_ascii_lowercase())
                .unwrap_or_default();
            let mode = match language {
                Some("json") => "json",
                Some("xml") => "xml",
                Some(_) => "text",
                None if content_type.contains("json") => "json",
                None if content_type.contains("xml") => "xml",
                None => "text",
            };
            if !text.is_empty() {
                draft::set_body_mode(doc, mode);
                draft::set_body(doc, mode, &text);
            }
        }
        "urlencoded" => {
            draft::set_body_mode(doc, "formUrlEncoded");
            let rows = pairs(list(body, "urlencoded"));
            draft::set_rows(doc, "body:form-urlencoded", &rows);
        }
        "formdata" => {
            let rows: Vec<MultipartRow> = list(body, "formdata")
                .iter()
                .filter(|part| !field(part, "key").is_empty())
                .map(|part| {
                    let source = part.get("src");
                    let file = str_of(part, "type") == "file"
                        || (str_of(part, "type") == "default" && source.is_some());
                    let value = if file {
                        PartValue::Files(match source {
                            Some(Value::Array(paths)) => paths.iter().map(text_of).collect(),
                            Some(Value::Null) | None => Vec::new(),
                            Some(path) => vec![text_of(path)],
                        })
                    } else {
                        PartValue::Text(field(part, "value"))
                    };
                    let content_type = field(part, "contentType");
                    MultipartRow {
                        original: None,
                        field: MultipartField {
                            name: field(part, "key"),
                            value,
                            content_type: (!content_type.is_empty()).then_some(content_type),
                            enabled: enabled(part),
                        },
                    }
                })
                .collect();
            draft::set_body_mode(doc, "multipartForm");
            draft::set_multipart(doc, &rows);
        }
        "file" => {
            let path = body.pointer("/file/src").map(text_of).unwrap_or_default();
            if !path.is_empty() {
                draft::set_body_mode(doc, "file");
                draft::set_body_file(doc, &path, "application/octet-stream");
            }
        }
        "graphql" => {
            let graphql = match body.get("graphql") {
                Some(Value::String(text)) => serde_json::from_str(text).unwrap_or_default(),
                Some(value) => value.clone(),
                None => Value::Null,
            };
            draft::set_field(doc, "meta", "type", "graphql");
            draft::set_body_mode(doc, "graphql");
            draft::set_text(doc, "body:graphql", &field(&graphql, "query"));
            draft::set_text(doc, "body:graphql:vars", &field(&graphql, "variables"));
        }
        _ => {}
    }
}

/// The fields of an authentication method: a list in v2.1, an object in v2.0.
fn auth_fields(auth: &Value, kind: &str) -> Map<String, Value> {
    match auth.get(kind) {
        Some(Value::Object(map)) => map.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                let value = item.get("value").cloned().unwrap_or_default();
                (field(item, "key"), value)
            })
            .collect(),
        _ => Map::new(),
    }
}

fn auth_of(doc: &mut Document, request: bool, auth: &Value, report: &mut Report) {
    let kind = str_of(auth, "type");
    let values = Value::Object(auth_fields(auth, kind));
    let get = |key: &str| field(&values, key);
    let same = |keys: &[&'static str]| -> Vec<(&'static str, String)> {
        keys.iter().map(|key| (*key, get(key))).collect()
    };
    let (mode, fields): (&str, Vec<(&str, String)>) = match kind {
        "noauth" => {
            if request {
                draft::set_auth_mode(doc, "none");
            } else {
                draft::set_field(doc, "auth", "mode", "none");
            }
            return;
        }
        "basic" | "digest" => (
            if kind == "basic" { "basic" } else { "digest" },
            same(&["username", "password"]),
        ),
        "bearer" => ("bearer", same(&["token"])),
        "ntlm" => ("ntlm", same(&["username", "password", "domain"])),
        "apikey" => {
            let placement = if get("in") == "query" {
                "queryparams"
            } else {
                "header"
            };
            let mut fields = same(&["key", "value"]);
            fields.push(("placement", placement.to_string()));
            ("apikey", fields)
        }
        "awsv4" => (
            "awsv4",
            vec![
                ("accessKeyId", get("accessKey")),
                ("secretAccessKey", get("secretKey")),
                ("sessionToken", get("sessionToken")),
                ("service", get("service")),
                ("region", get("region")),
            ],
        ),
        "edgegrid" => (
            "akamai-edgegrid",
            same(&[
                "accessToken",
                "clientToken",
                "clientSecret",
                "nonce",
                "timestamp",
                "baseURL",
                "headersToSign",
                "maxBodySize",
            ]),
        ),
        "oauth1" => (
            "oauth1",
            vec![
                ("consumer_key", get("consumerKey")),
                ("consumer_secret", get("consumerSecret")),
                ("access_token", get("token")),
                ("token_secret", get("tokenSecret")),
                ("callback_url", get("callback")),
                ("verifier", get("verifier")),
                ("signature_method", get("signatureMethod")),
                ("private_key", get("privateKey")),
                ("timestamp", get("timestamp")),
                ("nonce", get("nonce")),
                ("version", get("version")),
                ("realm", get("realm")),
                (
                    "placement",
                    if get("addParamsToHeader") == "false" {
                        "query".to_string()
                    } else {
                        "header".to_string()
                    },
                ),
            ],
        ),
        "oauth2" => ("oauth2", oauth2(&get)),
        "" => return,
        other => {
            report
                .other
                .push(format!("`{other}` authentication is not supported"));
            return;
        }
    };
    set_auth(doc, request, mode, &fields);
}

fn oauth2(get: &dyn Fn(&str) -> String) -> Vec<(&'static str, String)> {
    let kind = get("grant_type");
    let grant = match kind.as_str() {
        "authorization_code" | "authorization_code_with_pkce" => "authorization_code",
        "password_credentials" => "password",
        "implicit" => "implicit",
        _ => "client_credentials",
    };
    let mut fields = vec![
        ("grant_type", grant.to_string()),
        ("access_token_url", get("accessTokenUrl")),
        ("refresh_token_url", get("refreshTokenUrl")),
        ("client_id", get("clientId")),
        ("client_secret", get("clientSecret")),
        ("scope", get("scope")),
        ("state", get("state")),
        ("credentials_id", get("tokenName")),
        (
            "credentials_placement",
            if get("client_authentication") == "body" {
                "body".to_string()
            } else {
                "basic_auth_header".to_string()
            },
        ),
    ];
    if get("addTokenTo") == "queryParams" {
        fields.push(("token_placement", "url".to_string()));
        fields.push(("token_query_key", "access_token".to_string()));
    } else {
        fields.push(("token_placement", "header".to_string()));
        let prefix = get("headerPrefix");
        fields.push((
            "token_header_prefix",
            if prefix.is_empty() {
                "Bearer".to_string()
            } else {
                prefix
            },
        ));
    }
    match grant {
        "authorization_code" => {
            fields.push(("authorization_url", get("authUrl")));
            fields.push(("callback_url", get("redirect_uri")));
            fields.push(("pkce", (kind == "authorization_code_with_pkce").to_string()));
        }
        "implicit" => {
            fields.push(("authorization_url", get("authUrl")));
            fields.push(("callback_url", get("redirect_uri")));
        }
        "password" => {
            fields.push(("username", get("username")));
            fields.push(("password", get("password")));
        }
        _ => {}
    }
    fields
}

/// A Postman environment. Secret values are not copied, because Brusso does
/// not write secrets into collection files.
pub(super) fn environment(value: &Value) -> (Environment, Vec<String>) {
    let mut environment = Environment {
        name: field(value, "name"),
        ..Environment::default()
    };
    for item in list(value, "values") {
        let name = variable_name(&field(item, "key"));
        if name.is_empty() {
            continue;
        }
        let on = item.get("enabled").and_then(Value::as_bool) != Some(false);
        if str_of(item, "type") == "secret" {
            environment.secrets.push(row(name, "", on));
        } else {
            environment
                .variables
                .push(row(name, field(item, "value"), on));
        }
    }
    let mut warnings = Vec::new();
    if !environment.secrets.is_empty() {
        warnings.push(format!(
            "{} secret variables were added without their values",
            environment.secrets.len()
        ));
    }
    (environment, warnings)
}

// ---- export ------------------------------------------------------------

/// The open collection as a Postman v2.1 collection.
pub fn export(root: &Path) -> Result<String, String> {
    let collection = collection::Collection::open(root).map_err(|e| e.to_string())?;
    let format = collection.format;
    let mut out = Map::new();
    out.insert(
        "info".into(),
        json!({
            "name": collection.name,
            "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json",
        }),
    );
    out.insert("item".into(), export_items(&collection.items, format)?);
    let settings = collection.root.join(format.collection_file());
    if settings.is_file() {
        let doc = read_document(&settings)?;
        if let Some(auth) = export_auth(&doc, doc.get("auth", "mode").unwrap_or("none")) {
            out.insert("auth".into(), auth);
        }
        let events = export_events(&doc);
        if !events.is_empty() {
            out.insert("event".into(), events.into());
        }
        let variables: Vec<Value> = doc.request_vars().iter().map(key_value).collect();
        if !variables.is_empty() {
            out.insert("variable".into(), variables.into());
        }
        if !doc.docs().is_empty() {
            out["info"]["description"] = doc.docs().into();
        }
    }
    serde_json::to_string_pretty(&Value::Object(out)).map_err(|e| e.to_string())
}

fn export_items(
    items: &[collection::Item],
    format: crate::format::Format,
) -> Result<Value, String> {
    let mut out = Vec::new();
    for item in items {
        match item {
            collection::Item::Folder(folder) => {
                let mut entry = Map::new();
                entry.insert("name".into(), folder.name.clone().into());
                entry.insert("item".into(), export_items(&folder.items, format)?);
                let settings = folder.path.join(format.folder_file());
                if fs::symlink_metadata(&settings).is_ok() {
                    let doc = read_document(&settings)?;
                    if let Some(auth) = export_auth(&doc, doc.get("auth", "mode").unwrap_or("none"))
                    {
                        entry.insert("auth".into(), auth);
                    }
                    let events = export_events(&doc);
                    if !events.is_empty() {
                        entry.insert("event".into(), events.into());
                    }
                }
                out.push(Value::Object(entry));
            }
            collection::Item::Request(request) => {
                // Only HTTP requests have a Postman shape.
                if request.method.is_none() {
                    continue;
                }
                let doc = read_document(&request.path)?;
                out.push(export_request(&request.name, &doc));
            }
        }
    }
    Ok(out.into())
}

fn key_value(pair: &KeyValue) -> Value {
    let mut out = json!({ "key": pair.name, "value": pair.value });
    if !pair.enabled {
        out["disabled"] = true.into();
    }
    out
}

fn export_url(doc: &Document) -> Value {
    let raw = doc.url().unwrap_or_default();
    let mut url = json!({ "raw": raw });
    let without_query = raw.split(['?', '#']).next().unwrap_or_default();
    let (protocol, rest) = match without_query.split_once("://") {
        Some((protocol, rest)) => (Some(protocol), rest),
        None => (None, without_query),
    };
    if let Some(protocol) = protocol {
        url["protocol"] = protocol.into();
    }
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = match host.rsplit_once(':') {
        Some((host, port)) if port.chars().all(|c| c.is_ascii_digit()) => (host, Some(port)),
        _ => (host, None),
    };
    let host: Vec<&str> = if host.contains("{{") {
        vec![host]
    } else {
        host.split('.').collect()
    };
    url["host"] = json!(host);
    if let Some(port) = port {
        url["port"] = port.into();
    }
    if !path.is_empty() {
        url["path"] = json!(path.split('/').collect::<Vec<_>>());
    }
    let query: Vec<Value> = doc.query_params().iter().map(key_value).collect();
    if !query.is_empty() {
        url["query"] = query.into();
    }
    let variables: Vec<Value> = doc.path_params().iter().map(key_value).collect();
    if !variables.is_empty() {
        url["variable"] = variables.into();
    }
    url
}

fn export_body(doc: &Document) -> Option<Value> {
    let mode = doc.body_mode();
    Some(match mode {
        "json" | "text" | "xml" | "sparql" => {
            let language = match mode {
                "json" | "xml" => mode,
                _ => "text",
            };
            json!({
                "mode": "raw",
                "raw": doc.body(mode).unwrap_or_default(),
                "options": { "raw": { "language": language } },
            })
        }
        "formUrlEncoded" => json!({
            "mode": "urlencoded",
            "urlencoded": doc
                .key_values("body:form-urlencoded")
                .iter()
                .map(key_value)
                .collect::<Vec<_>>(),
        }),
        "multipartForm" => json!({
            "mode": "formdata",
            "formdata": doc
                .multipart_fields()
                .iter()
                .map(|part| {
                    let mut out = match &part.value {
                        PartValue::Text(text) => {
                            json!({ "key": part.name, "type": "text", "value": text })
                        }
                        PartValue::Files(paths) => {
                            let source = match paths.as_slice() {
                                [one] => Value::from(one.as_str()),
                                many => json!(many),
                            };
                            json!({ "key": part.name, "type": "file", "src": source })
                        }
                    };
                    if let Some(content_type) = &part.content_type {
                        out["contentType"] = content_type.as_str().into();
                    }
                    if !part.enabled {
                        out["disabled"] = true.into();
                    }
                    out
                })
                .collect::<Vec<_>>(),
        }),
        "file" => {
            let (path, _) = doc.body_file()?;
            json!({ "mode": "file", "file": { "src": path } })
        }
        "graphql" => json!({
            "mode": "graphql",
            "graphql": {
                "query": doc.text_block("body:graphql").unwrap_or_default(),
                "variables": doc.text_block("body:graphql:vars").unwrap_or_default(),
            },
        }),
        _ => return None,
    })
}

/// `None` leaves Postman's own default, which is to inherit.
fn export_auth(doc: &Document, mode: &str) -> Option<Value> {
    let block = format!("auth:{mode}");
    let get = |key: &str| doc.get(&block, key).unwrap_or_default().to_string();
    let listed = |kind: &str, fields: Vec<(&str, String)>| {
        let fields: Vec<Value> = fields
            .into_iter()
            .filter(|(_, value)| !value.is_empty())
            .map(|(key, value)| json!({ "key": key, "value": value, "type": "string" }))
            .collect();
        let mut out = json!({ "type": kind });
        out[kind] = fields.into();
        out
    };
    let same = |keys: &[&'static str]| -> Vec<(&'static str, String)> {
        keys.iter().map(|key| (*key, get(key))).collect()
    };
    Some(match mode {
        "none" => json!({ "type": "noauth" }),
        "basic" => listed("basic", same(&["username", "password"])),
        "digest" => listed("digest", same(&["username", "password"])),
        "bearer" => listed("bearer", same(&["token"])),
        "ntlm" => listed("ntlm", same(&["username", "password", "domain"])),
        "apikey" => {
            let mut fields = same(&["key", "value"]);
            let place = if get("placement") == "queryparams" {
                "query"
            } else {
                "header"
            };
            fields.push(("in", place.to_string()));
            listed("apikey", fields)
        }
        "awsv4" => listed(
            "awsv4",
            vec![
                ("accessKey", get("accessKeyId")),
                ("secretKey", get("secretAccessKey")),
                ("sessionToken", get("sessionToken")),
                ("service", get("service")),
                ("region", get("region")),
            ],
        ),
        "oauth1" => listed(
            "oauth1",
            vec![
                ("consumerKey", get("consumer_key")),
                ("consumerSecret", get("consumer_secret")),
                ("token", get("access_token")),
                ("tokenSecret", get("token_secret")),
                ("signatureMethod", get("signature_method")),
                ("privateKey", get("private_key")),
                ("version", get("version")),
                ("realm", get("realm")),
            ],
        ),
        "oauth2" => {
            let grant = match get("grant_type").as_str() {
                "password" => "password_credentials".to_string(),
                "authorization_code" if get("pkce") == "true" => {
                    "authorization_code_with_pkce".to_string()
                }
                other => other.to_string(),
            };
            listed(
                "oauth2",
                vec![
                    ("grant_type", grant),
                    ("accessTokenUrl", get("access_token_url")),
                    ("refreshTokenUrl", get("refresh_token_url")),
                    ("authUrl", get("authorization_url")),
                    ("redirect_uri", get("callback_url")),
                    ("clientId", get("client_id")),
                    ("clientSecret", get("client_secret")),
                    ("username", get("username")),
                    ("password", get("password")),
                    ("scope", get("scope")),
                    ("state", get("state")),
                ],
            )
        }
        // `inherit`, and modes Postman does not have.
        _ => return None,
    })
}

fn export_events(doc: &Document) -> Vec<Value> {
    let tests = [doc.post_response_script(), doc.tests()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    [("prerequest", doc.pre_request_script()), ("test", &tests)]
        .into_iter()
        .filter(|(_, source)| !source.is_empty())
        .map(|(listen, source)| {
            let source = scripts::to_postman(source);
            json!({
                "listen": listen,
                "script": {
                    "type": "text/javascript",
                    "exec": source.lines().collect::<Vec<_>>(),
                },
            })
        })
        .collect()
}

fn export_request(name: &str, doc: &Document) -> Value {
    let mut request = json!({
        "method": doc.method().unwrap_or_else(|| "GET".to_string()),
        "header": doc.headers().iter().map(key_value).collect::<Vec<_>>(),
        "url": export_url(doc),
    });
    if let Some(body) = export_body(doc) {
        request["body"] = body;
    }
    if let Some(auth) = export_auth(doc, doc.auth_mode()) {
        request["auth"] = auth;
    }
    if !doc.docs().is_empty() {
        request["description"] = doc.docs().into();
    }
    let mut item = json!({ "name": name, "request": request });
    let mut behavior = Map::new();
    if doc.get("settings", "encodeUrl") == Some("false") {
        behavior.insert("disableUrlEncoding".into(), true.into());
    }
    let settings = doc.settings();
    if settings.follow_redirects == Some(false) {
        behavior.insert("followRedirects".into(), false.into());
    }
    if let Some(max) = settings.max_redirects.filter(|max| *max != 5) {
        behavior.insert("maxRedirects".into(), max.into());
    }
    if settings.forward_authorization == Some(true) {
        behavior.insert("followAuthorizationHeader".into(), true.into());
    }
    if !behavior.is_empty() {
        item["protocolProfileBehavior"] = behavior.into();
    }
    let events = export_events(doc);
    if !events.is_empty() {
        item["event"] = events.into();
    }
    item
}
