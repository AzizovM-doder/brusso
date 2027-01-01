//! OpenAPI 3 and Swagger 2 descriptions.

use std::collections::HashSet;
use std::path::Path;

use brusso_bru::{Document, KeyValue, MultipartField, PartValue};
use serde_json::{json, Map, Value};

use super::{blank, blank_request, row, set_auth, text_of, Collection, Environment, Node};
use crate::collection::{self, read_document};
use crate::draft::{self, MultipartRow};
use crate::examples::Example;
use crate::inherit::Chain;
use crate::mock::Route;

const METHODS: [&str; 8] = [
    "get", "post", "put", "patch", "delete", "head", "options", "trace",
];
/// How deep an example is built from a schema.
const MAX_SCHEMA_DEPTH: usize = 8;
/// How many values one example may hold, so that a schema that refers to
/// itself many times stays small.
const MAX_SAMPLE_NODES: usize = 2000;

fn str_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Follows local `$ref`s. References to other files are left unresolved.
fn resolve<'a>(root: &'a Value, mut value: &'a Value) -> &'a Value {
    for _ in 0..16 {
        let Some(reference) = value.get("$ref").and_then(Value::as_str) else {
            break;
        };
        match reference
            .strip_prefix('#')
            .and_then(|pointer| root.pointer(pointer))
        {
            Some(found) => value = found,
            None => break,
        }
    }
    value
}

/// An example of what `schema` describes.
fn sample(root: &Value, schema: &Value, depth: usize, budget: &mut usize) -> Value {
    let schema = resolve(root, schema);
    *budget = budget.saturating_sub(1);
    for key in ["example", "default", "const"] {
        if let Some(value) = schema.get(key) {
            return value.clone();
        }
    }
    if let Some(value) = schema.get("enum").and_then(|e| e.get(0)) {
        return value.clone();
    }
    if depth >= MAX_SCHEMA_DEPTH || *budget == 0 {
        return Value::Null;
    }
    if let Some(parts) = schema.get("allOf").and_then(Value::as_array) {
        let mut merged = Map::new();
        for part in parts {
            if let Value::Object(map) = sample(root, part, depth + 1, budget) {
                merged.extend(map);
            }
        }
        return Value::Object(merged);
    }
    for key in ["oneOf", "anyOf"] {
        if let Some(first) = schema.get(key).and_then(|v| v.get(0)) {
            return sample(root, first, depth + 1, budget);
        }
    }
    let kind = match schema.get("type") {
        Some(Value::String(kind)) => kind.as_str(),
        // OpenAPI 3.1 lists the types, often with `null`.
        Some(Value::Array(kinds)) => kinds
            .iter()
            .filter_map(Value::as_str)
            .find(|k| *k != "null")
            .unwrap_or("null"),
        _ if schema.get("properties").is_some() => "object",
        _ => "null",
    };
    match kind {
        "object" => {
            let mut out = Map::new();
            if let Some(properties) = schema.get("properties").and_then(Value::as_object) {
                for (name, property) in properties {
                    if *budget == 0 {
                        break;
                    }
                    out.insert(name.clone(), sample(root, property, depth + 1, budget));
                }
            }
            Value::Object(out)
        }
        "array" => match schema.get("items") {
            Some(items) => json!([sample(root, items, depth + 1, budget)]),
            None => json!([]),
        },
        "string" => Value::from(match str_of(schema, "format") {
            "date" => "2026-01-01",
            "date-time" => "2026-01-01T00:00:00Z",
            "email" => "user@example.com",
            "uuid" => "00000000-0000-0000-0000-000000000000",
            "uri" => "https://example.com",
            _ => "",
        }),
        "integer" | "number" => Value::from(0),
        "boolean" => Value::from(false),
        _ => Value::Null,
    }
}

fn example_of(root: &Value, holder: &Value) -> Option<Value> {
    if let Some(example) = holder.get("example") {
        return Some(example.clone());
    }
    let named = holder.get("examples")?.as_object()?.values().next()?;
    resolve(root, named).get("value").cloned()
}

/// The text a parameter or form field starts with.
fn value_of(root: &Value, holder: &Value) -> String {
    let example = example_of(root, holder).or_else(|| {
        // Swagger 2 keeps the type on the parameter itself.
        let schema = resolve(root, holder.get("schema").unwrap_or(holder));
        ["example", "default"]
            .iter()
            .find_map(|key| schema.get(*key).cloned())
            .or_else(|| schema.get("enum").and_then(|e| e.get(0)).cloned())
    });
    example.map(|v| text_of(&v)).unwrap_or_default()
}

/// `/users/{id}` as Bruno writes it, `/users/:id`.
fn colon_path(path: &str) -> String {
    let mut out = String::new();
    let mut rest = path;
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else {
            break;
        };
        out.push_str(&rest[..open]);
        out.push(':');
        out.push_str(&rest[open + 1..open + close]);
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    out
}

/// The base URLs of the description, with a name for each.
fn servers(root: &Value) -> Vec<(String, String)> {
    if root.get("swagger").is_some() {
        let host = str_of(root, "host");
        let base = str_of(root, "basePath").trim_end_matches('/');
        let scheme = root
            .get("schemes")
            .and_then(|s| s.get(0))
            .and_then(Value::as_str)
            .unwrap_or("https");
        let url = if host.is_empty() {
            base.to_string()
        } else {
            format!("{scheme}://{host}{base}")
        };
        return vec![("Server".to_string(), url)];
    }
    let mut out = Vec::new();
    for (index, server) in root
        .get("servers")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let mut url = str_of(server, "url").to_string();
        if let Some(variables) = server.get("variables").and_then(Value::as_object) {
            for (name, variable) in variables {
                let value = variable.get("default").map(text_of).unwrap_or_default();
                url = url.replace(&format!("{{{name}}}"), &value);
            }
        }
        let name = match str_of(server, "description").trim() {
            "" => format!("Server {}", index + 1),
            text => text.chars().take(60).collect(),
        };
        out.push((name, url.trim_end_matches('/').to_string()));
    }
    out
}

/// A mock answer for every response of every operation: its example, or one
/// built from its schema.
pub(super) fn mock_routes(root: &Value, file: &Path) -> Result<Vec<Route>, String> {
    let paths = root
        .get("paths")
        .and_then(Value::as_object)
        .ok_or("the description has no paths")?;
    // `https://host/v2` puts every path below `/v2`.
    let base = servers(root)
        .first()
        .map(|(_, url)| crate::mock::path_of(url).0)
        .unwrap_or_default();
    let base = base.trim_end_matches('/');
    let mut routes = Vec::new();
    for (path, item) in paths {
        let item = resolve(root, item);
        for method in METHODS {
            let Some(operation) = item.get(method) else {
                continue;
            };
            let name = ["summary", "operationId"]
                .iter()
                .map(|key| str_of(operation, key))
                .find(|text| !text.is_empty())
                .unwrap_or(path);
            let Some(responses) = operation.get("responses").and_then(Value::as_object) else {
                continue;
            };
            for (code, response) in responses {
                // `default` and ranges such as `2XX` have no one status.
                let Ok(status) = code.parse::<u16>() else {
                    continue;
                };
                let response = resolve(root, response);
                let (content_type, body) = mock_body(root, response);
                let full = format!("{base}{}", colon_path(path));
                routes.push(Route {
                    method: method.to_ascii_uppercase(),
                    path: full.clone(),
                    query: Vec::new(),
                    request: name.to_string(),
                    file: file.to_path_buf(),
                    example: Example {
                        name: format!("{code} {}", str_of(response, "description"))
                            .trim()
                            .to_string(),
                        method: method.to_ascii_uppercase(),
                        url: full,
                        status,
                        status_text: String::new(),
                        headers: content_type
                            .iter()
                            .map(|t| ("Content-Type".to_string(), t.clone()))
                            .collect(),
                        body_type: Example::body_type_of(
                            content_type.as_deref().unwrap_or_default(),
                        )
                        .to_string(),
                        body,
                    },
                });
            }
        }
    }
    if routes.is_empty() {
        return Err("the description has no response with a status code".to_string());
    }
    Ok(routes)
}

/// The type and text of one response: OpenAPI 3 keeps them under `content`,
/// Swagger 2 on the response itself.
fn mock_body(root: &Value, response: &Value) -> (Option<String>, String) {
    let content = response.get("content").and_then(Value::as_object);
    let picked = content.and_then(|content| {
        content
            .iter()
            .find(|(kind, _)| kind.contains("json"))
            .or_else(|| content.iter().next())
    });
    let (kind, holder) = match picked {
        Some((kind, holder)) => (kind.clone(), holder),
        None => ("application/json".to_string(), response),
    };
    let example = example_of(root, holder)
        .or_else(|| {
            response
                .get("examples")
                .and_then(|e| e.get("application/json"))
                .cloned()
        })
        .or_else(|| {
            holder
                .get("schema")
                .map(|schema| sample(root, schema, 0, &mut MAX_SAMPLE_NODES.clone()))
        });
    match example {
        None => (None, String::new()),
        Some(Value::String(text)) => (Some(kind), text),
        Some(value) => (
            Some(kind),
            serde_json::to_string_pretty(&value).unwrap_or_default(),
        ),
    }
}

fn scheme<'a>(root: &'a Value, name: &str) -> Option<&'a Value> {
    let schemes = root
        .pointer("/components/securitySchemes")
        .or_else(|| root.get("securityDefinitions"))?;
    Some(resolve(root, schemes.get(name)?))
}

/// The first security requirement as an authentication method. `Some(None)`
/// says that there is deliberately none.
type Security = Option<Option<(&'static str, Vec<(&'static str, String)>)>>;

fn security(root: &Value, holder: &Value) -> Security {
    let requirements = holder.get("security")?.as_array()?;
    let Some(name) = requirements
        .first()
        .and_then(Value::as_object)
        .and_then(|r| r.keys().next())
    else {
        return Some(None);
    };
    let scheme = scheme(root, name)?;
    let kind = str_of(scheme, "type");
    let http = str_of(scheme, "scheme").to_ascii_lowercase();
    let auth = match kind {
        "basic" => (
            "basic",
            vec![
                ("username", "{{username}}".to_string()),
                ("password", "{{password}}".to_string()),
            ],
        ),
        "http" if http == "basic" => (
            "basic",
            vec![
                ("username", "{{username}}".to_string()),
                ("password", "{{password}}".to_string()),
            ],
        ),
        "http" if http == "digest" => (
            "digest",
            vec![
                ("username", "{{username}}".to_string()),
                ("password", "{{password}}".to_string()),
            ],
        ),
        "http" if http == "bearer" => ("bearer", vec![("token", "{{token}}".to_string())]),
        "apiKey" => (
            "apikey",
            vec![
                ("key", str_of(scheme, "name").to_string()),
                ("value", "{{apiKey}}".to_string()),
                (
                    "placement",
                    if str_of(scheme, "in") == "query" {
                        "queryparams".to_string()
                    } else {
                        "header".to_string()
                    },
                ),
            ],
        ),
        "oauth2" => {
            // OpenAPI 3 names the flows; Swagger 2 has one, in the scheme.
            let flows = scheme.get("flows").and_then(Value::as_object);
            let (flow, details) = match flows.and_then(|f| f.iter().next()) {
                Some((flow, details)) => (flow.as_str(), details),
                None => (str_of(scheme, "flow"), scheme),
            };
            let grant = match flow {
                "authorizationCode" | "accessCode" => "authorization_code",
                "implicit" => "implicit",
                "password" => "password",
                _ => "client_credentials",
            };
            let scope = details
                .get("scopes")
                .and_then(Value::as_object)
                .map(|s| s.keys().cloned().collect::<Vec<_>>().join(" "))
                .unwrap_or_default();
            (
                "oauth2",
                vec![
                    ("grant_type", grant.to_string()),
                    (
                        "authorization_url",
                        str_of(details, "authorizationUrl").to_string(),
                    ),
                    ("access_token_url", str_of(details, "tokenUrl").to_string()),
                    ("client_id", "{{clientId}}".to_string()),
                    ("client_secret", "{{clientSecret}}".to_string()),
                    ("scope", scope),
                ],
            )
        }
        _ => return None,
    };
    Some(Some(auth))
}

pub(super) fn import(root: &Value) -> Result<Collection, String> {
    let paths = root
        .get("paths")
        .and_then(Value::as_object)
        .ok_or("the description has no paths")?;
    let info = root.get("info").cloned().unwrap_or_default();
    let mut settings = blank();
    let description = str_of(&info, "description").trim();
    if !description.is_empty() {
        draft::set_text(&mut settings, "docs", description);
    }
    if let Some(Some((mode, fields))) = security(root, root) {
        set_auth(&mut settings, false, mode, &fields);
    }

    // Folders in the order their tags first appear.
    let mut folders: Vec<(String, Vec<Node>)> = Vec::new();
    let mut loose = Vec::new();
    let mut cookies = 0;
    for (path, item) in paths {
        let item = resolve(root, item);
        for method in METHODS {
            let Some(operation) = item.get(method) else {
                continue;
            };
            let name = ["summary", "operationId"]
                .iter()
                .map(|key| str_of(operation, key).trim())
                .find(|text| !text.is_empty())
                .map(|text| text.chars().take(100).collect::<String>())
                .unwrap_or_else(|| format!("{} {path}", method.to_uppercase()));
            let mut doc = blank_request(&name);
            draft::set_method(&mut doc, &method.to_uppercase());
            operation_into(&mut doc, root, path, item, operation, &mut cookies);
            let node = Node::Request { name, doc };
            match operation
                .get("tags")
                .and_then(|t| t.get(0))
                .and_then(Value::as_str)
            {
                Some(tag) => match folders.iter_mut().find(|(name, _)| name == tag) {
                    Some((_, items)) => items.push(node),
                    None => folders.push((tag.to_string(), vec![node])),
                },
                None => loose.push(node),
            }
        }
    }
    let mut items: Vec<Node> = folders
        .into_iter()
        .map(|(name, items)| Node::Folder {
            name,
            settings: blank(),
            items,
        })
        .collect();
    items.extend(loose);

    let environments = servers(root)
        .into_iter()
        .map(|(name, url)| Environment {
            name,
            variables: vec![row("baseUrl", url, true)],
            secrets: Vec::new(),
        })
        .collect();
    let mut warnings = Vec::new();
    if cookies > 0 {
        warnings.push(format!("{cookies} cookie parameters were left out"));
    }
    let name = match str_of(&info, "title").trim() {
        "" => "Imported API".to_string(),
        title => title.to_string(),
    };
    Ok(Collection {
        name,
        settings,
        items,
        environments,
        warnings,
    })
}

fn operation_into(
    doc: &mut Document,
    root: &Value,
    path: &str,
    item: &Value,
    operation: &Value,
    cookies: &mut usize,
) {
    // The operation's parameters replace the path's with the same name.
    let mut parameters: Vec<&Value> = Vec::new();
    for holder in [item, operation] {
        for parameter in holder
            .get("parameters")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let parameter = resolve(root, parameter);
            parameters.retain(|other| {
                (str_of(other, "name"), str_of(other, "in"))
                    != (str_of(parameter, "name"), str_of(parameter, "in"))
            });
            parameters.push(parameter);
        }
    }
    let mut query = Vec::new();
    let mut path_params = Vec::new();
    let mut headers = Vec::new();
    let mut form: Vec<&Value> = Vec::new();
    let mut body_parameter = None;
    for parameter in parameters {
        let name = str_of(parameter, "name");
        let required = parameter.get("required").and_then(Value::as_bool) == Some(true);
        let value = value_of(root, parameter);
        match str_of(parameter, "in") {
            "query" => query.push(row(name, value, required)),
            "path" => path_params.push(row(name, value, true)),
            "header" => headers.push(row(name, value, required)),
            "cookie" => *cookies += 1,
            "formData" => form.push(parameter),
            "body" => body_parameter = Some(parameter),
            _ => {}
        }
    }

    draft::set_url(doc, &format!("{{{{baseUrl}}}}{}", colon_path(path)));
    if !query.is_empty() {
        draft::set_rows(doc, "params:query", &query);
    }
    if !path_params.is_empty() {
        draft::set_rows(doc, "params:path", &path_params);
    }

    if let Some(content) = operation
        .get("requestBody")
        .map(|b| resolve(root, b))
        .and_then(|b| b.get("content"))
        .and_then(Value::as_object)
    {
        request_body(doc, root, content);
    } else if let Some(parameter) = body_parameter {
        let mut budget = MAX_SAMPLE_NODES;
        let schema = parameter.get("schema").unwrap_or(&Value::Null);
        set_json(doc, &sample(root, schema, 0, &mut budget));
    } else if !form.is_empty() {
        let files = form.iter().any(|p| str_of(p, "type") == "file");
        let fields = form
            .iter()
            .map(|p| {
                (
                    str_of(p, "name").to_string(),
                    value_of(root, p),
                    str_of(p, "type") == "file",
                )
            })
            .collect();
        set_form(doc, files, fields);
    }

    if !headers.is_empty() {
        draft::set_rows(doc, "headers", &headers);
    }
    match security(root, operation) {
        // The collection's own requirement is inherited.
        Some(_) if operation.get("security") == root.get("security") => {}
        Some(Some((mode, fields))) => set_auth(doc, true, mode, &fields),
        Some(None) => draft::set_auth_mode(doc, "none"),
        None => {}
    }
    let docs = str_of(operation, "description").trim();
    if !docs.is_empty() {
        draft::set_text(doc, "docs", docs);
    }
}

fn set_json(doc: &mut Document, value: &Value) {
    let text = match value {
        Value::String(text) => text.clone(),
        value => serde_json::to_string_pretty(value).unwrap_or_default(),
    };
    draft::set_body_mode(doc, "json");
    draft::set_body(doc, "json", &text);
}

/// `fields`: name, value, and whether it is a file.
fn set_form(doc: &mut Document, multipart: bool, fields: Vec<(String, String, bool)>) {
    if multipart {
        let rows: Vec<MultipartRow> = fields
            .into_iter()
            .map(|(name, value, file)| MultipartRow {
                original: None,
                field: MultipartField {
                    name,
                    value: if file {
                        PartValue::Files(Vec::new())
                    } else {
                        PartValue::Text(value)
                    },
                    content_type: None,
                    enabled: true,
                },
            })
            .collect();
        draft::set_body_mode(doc, "multipartForm");
        draft::set_multipart(doc, &rows);
    } else {
        let rows: Vec<KeyValue> = fields
            .into_iter()
            .map(|(name, value, _)| row(name, value, true))
            .collect();
        draft::set_body_mode(doc, "formUrlEncoded");
        draft::set_rows(doc, "body:form-urlencoded", &rows);
    }
}

fn request_body(doc: &mut Document, root: &Value, content: &Map<String, Value>) {
    let is_json = |kind: &str| kind.starts_with("application/json") || kind.contains("+json");
    let chosen = content
        .iter()
        .find(|(kind, _)| is_json(kind))
        .or_else(|| content.iter().next());
    let Some((kind, media)) = chosen else {
        return;
    };
    let schema = media
        .get("schema")
        .map(|s| resolve(root, s))
        .unwrap_or(&Value::Null);
    let mut budget = MAX_SAMPLE_NODES;
    let value = example_of(root, media).unwrap_or_else(|| sample(root, schema, 0, &mut budget));
    let multipart = kind.starts_with("multipart/");
    if multipart || kind.starts_with("application/x-www-form-urlencoded") {
        let fields = schema
            .get("properties")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .map(|(name, property)| {
                let property = resolve(root, property);
                let binary = |p: &Value| str_of(p, "format") == "binary";
                let file = binary(property) || property.get("items").is_some_and(binary);
                let text = value.get(name).map(text_of).unwrap_or_default();
                (name.clone(), text, file)
            })
            .collect();
        set_form(doc, multipart, fields);
    } else if is_json(kind) {
        set_json(doc, &value);
    } else {
        let mode = if kind.contains("xml") { "xml" } else { "text" };
        draft::set_body_mode(doc, mode);
        if let Value::String(text) = &value {
            draft::set_body(doc, mode, text);
        }
    }
}

// ---- export ------------------------------------------------------------

#[derive(Default)]
struct Export {
    paths: Map<String, Value>,
    servers: Vec<Value>,
    schemes: Map<String, Value>,
    ids: HashSet<String>,
}

/// The open collection as an OpenAPI 3 description, in YAML or JSON.
pub fn export(root: &Path, yaml: bool) -> Result<String, String> {
    let collection = collection::Collection::open(root).map_err(|e| e.to_string())?;
    let mut out = Export::default();
    export_items(&mut out, &collection, &collection.items, None)?;
    let mut document = json!({
        "openapi": "3.0.3",
        "info": { "title": collection.name, "version": "1.0.0" },
    });
    if !out.servers.is_empty() {
        document["servers"] = out.servers.into();
    }
    document["paths"] = out.paths.into();
    if !out.schemes.is_empty() {
        document["components"] = json!({ "securitySchemes": out.schemes });
    }
    if yaml {
        serde_yaml_ng::to_string(&document).map_err(|e| e.to_string())
    } else {
        serde_json::to_string_pretty(&document).map_err(|e| e.to_string())
    }
}

fn export_items(
    out: &mut Export,
    collection: &collection::Collection,
    items: &[collection::Item],
    tag: Option<&str>,
) -> Result<(), String> {
    for item in items {
        match item {
            collection::Item::Folder(folder) => {
                export_items(out, collection, &folder.items, Some(&folder.name))?;
            }
            collection::Item::Request(request) => {
                if request.method.is_none() {
                    continue;
                }
                let doc = read_document(&request.path)?;
                let effective = Chain::load(&collection.root, &request.path).apply(&doc);
                operation(out, collection, &request.name, tag, &doc, &effective);
            }
        }
    }
    Ok(())
}

/// Splits a URL into the server and the path under it.
fn split_url(url: &str) -> (String, String) {
    let url = url.split(['?', '#']).next().unwrap_or_default();
    let after_host = if let Some(rest) = url.strip_prefix("{{") {
        // `{{baseUrl}}/users`: the variable is the server.
        match rest.find("}}") {
            Some(end) => 2 + end + 2,
            None => 0,
        }
    } else {
        let start = url.find("://").map_or(0, |at| at + 3);
        url[start..].find('/').map_or(url.len(), |at| start + at)
    };
    let (server, path) = url.split_at(after_host);
    let path = format!("/{}", path.trim_start_matches('/'));
    (server.to_string(), path)
}

/// `:id` and `{{id}}` segments as OpenAPI templates, and their names.
fn template_path(path: &str) -> (String, Vec<String>) {
    let mut names = Vec::new();
    let segments: Vec<String> = path
        .split('/')
        .map(|segment| {
            if let Some(name) = segment.strip_prefix(':') {
                names.push(name.to_string());
                format!("{{{name}}}")
            } else {
                let mut out = segment.to_string();
                while let Some(open) = out.find("{{") {
                    let Some(length) = out[open + 2..].find("}}") else {
                        break;
                    };
                    let name = out[open + 2..open + 2 + length].trim().to_string();
                    out.replace_range(open..open + 4 + length, &format!("{{{name}}}"));
                    names.push(name);
                }
                out
            }
        })
        .collect();
    (segments.join("/"), names)
}

/// The schema of an example value.
fn schema_of(value: &Value, depth: usize) -> Value {
    if depth >= MAX_SCHEMA_DEPTH {
        return json!({});
    }
    match value {
        Value::Null => json!({ "nullable": true }),
        Value::Bool(_) => json!({ "type": "boolean" }),
        Value::Number(n) if n.is_i64() || n.is_u64() => json!({ "type": "integer" }),
        Value::Number(_) => json!({ "type": "number" }),
        Value::String(_) => json!({ "type": "string" }),
        Value::Array(items) => json!({
            "type": "array",
            "items": items.first().map_or_else(|| json!({}), |v| schema_of(v, depth + 1)),
        }),
        Value::Object(map) => json!({
            "type": "object",
            "properties": map
                .iter()
                .map(|(k, v)| (k.clone(), schema_of(v, depth + 1)))
                .collect::<Map<_, _>>(),
        }),
    }
}

fn parameter(pair: &KeyValue, place: &str) -> Value {
    let mut out = json!({
        "name": pair.name,
        "in": place,
        "schema": { "type": "string" },
    });
    if place == "path" {
        out["required"] = true.into();
    }
    if !pair.value.is_empty() {
        out["example"] = pair.value.as_str().into();
    }
    out
}

fn operation(
    out: &mut Export,
    collection: &collection::Collection,
    name: &str,
    tag: Option<&str>,
    doc: &Document,
    effective: &Document,
) {
    let method = doc.method().unwrap_or_default().to_lowercase();
    if !METHODS.contains(&method.as_str()) {
        return;
    }
    let (server, path) = split_url(doc.url().unwrap_or_default());
    let server = server_url(collection, &server);
    if let Some(url) = &server {
        if !out.servers.iter().any(|s| s["url"] == url.as_str()) {
            out.servers.push(json!({ "url": url }));
        }
    }
    let (path, names) = template_path(&path);
    let entry = out
        .paths
        .entry(path)
        .or_insert_with(|| Value::Object(Map::new()));
    // OpenAPI has one operation per path and method.
    if entry.get(&method).is_some() {
        return;
    }

    let mut id = name.to_string();
    let mut number = 2;
    while !out.ids.insert(id.clone()) {
        id = format!("{name} {number}");
        number += 1;
    }
    let mut parameters = Vec::new();
    let declared = doc.path_params();
    for name in &names {
        let value = declared
            .iter()
            .find(|p| &p.name == name)
            .map(|p| p.value.clone())
            .unwrap_or_default();
        parameters.push(parameter(&row(name.clone(), value, true), "path"));
    }
    let mut query = doc.query_params();
    if query.is_empty() {
        query = doc
            .url()
            .unwrap_or_default()
            .split_once('?')
            .map(|(_, q)| {
                q.split('&')
                    .filter(|p| !p.is_empty())
                    .map(|p| {
                        let (name, value) = p.split_once('=').unwrap_or((p, ""));
                        row(name, value, true)
                    })
                    .collect()
            })
            .unwrap_or_default();
    }
    for pair in query.iter().filter(|p| p.enabled) {
        parameters.push(parameter(pair, "query"));
    }
    for pair in effective.headers().iter().filter(|p| p.enabled) {
        // OpenAPI describes these two elsewhere.
        if !["authorization", "content-type"]
            .iter()
            .any(|h| pair.name.eq_ignore_ascii_case(h))
        {
            parameters.push(parameter(pair, "header"));
        }
    }

    let mut operation = json!({ "summary": name, "operationId": id });
    if let Some(tag) = tag {
        operation["tags"] = json!([tag]);
    }
    if !doc.docs().is_empty() {
        operation["description"] = doc.docs().into();
    }
    if !parameters.is_empty() {
        operation["parameters"] = parameters.into();
    }
    if let Some(body) = body_of(doc) {
        operation["requestBody"] = body;
    }
    if let Some((id, scheme)) = scheme_of(effective) {
        operation["security"] = json!([{ id.clone(): [] }]);
        out.schemes.insert(id, scheme);
    }
    operation["responses"] = json!({ "200": { "description": "OK" } });
    entry[method.as_str()] = operation;
}

/// The server a URL starts with; a variable is looked up in the environments.
fn server_url(collection: &collection::Collection, server: &str) -> Option<String> {
    let variable = server.strip_prefix("{{").and_then(|s| s.strip_suffix("}}"));
    match variable {
        None => (!server.is_empty()).then(|| server.to_string()),
        Some(name) => collection
            .environments
            .iter()
            .flat_map(|e| &e.environment.variables)
            .find(|v| v.enabled && v.name == name.trim() && !v.value.is_empty())
            .map(|v| v.value.trim_end_matches('/').to_string()),
    }
}

fn body_of(doc: &Document) -> Option<Value> {
    let mode = doc.body_mode();
    let object = |fields: Vec<(String, Value, bool)>| {
        let mut properties = Map::new();
        for (name, value, file) in fields {
            let schema = if file {
                json!({ "type": "string", "format": "binary" })
            } else {
                json!({ "type": "string", "example": value })
            };
            properties.insert(name, schema);
        }
        json!({ "schema": { "type": "object", "properties": properties } })
    };
    let (kind, media) = match mode {
        "json" => {
            let text = doc.body(mode).unwrap_or_default();
            let media = match serde_json::from_str::<Value>(text) {
                Ok(value) => json!({ "schema": schema_of(&value, 0), "example": value }),
                Err(_) => json!({ "example": text }),
            };
            ("application/json", media)
        }
        "xml" => ("application/xml", json!({ "example": doc.body(mode) })),
        "text" => ("text/plain", json!({ "example": doc.body(mode) })),
        "sparql" => (
            "application/sparql-query",
            json!({ "example": doc.body(mode) }),
        ),
        "formUrlEncoded" => (
            "application/x-www-form-urlencoded",
            object(
                doc.key_values("body:form-urlencoded")
                    .into_iter()
                    .filter(|p| p.enabled)
                    .map(|p| (p.name, p.value.into(), false))
                    .collect(),
            ),
        ),
        "multipartForm" => (
            "multipart/form-data",
            object(
                doc.multipart_fields()
                    .into_iter()
                    .filter(|p| p.enabled)
                    .map(|p| match p.value {
                        PartValue::Text(text) => (p.name, text.into(), false),
                        PartValue::Files(_) => (p.name, Value::Null, true),
                    })
                    .collect(),
            ),
        ),
        "file" => (
            "application/octet-stream",
            json!({ "schema": { "type": "string", "format": "binary" } }),
        ),
        _ => return None,
    };
    let mut content = Map::new();
    content.insert(kind.to_string(), media);
    Some(json!({ "content": content }))
}

/// The security scheme of the authentication a request is sent with.
fn scheme_of(doc: &Document) -> Option<(String, Value)> {
    let mode = doc.auth_mode();
    let block = format!("auth:{mode}");
    let get = |key: &str| doc.get(&block, key).unwrap_or_default();
    Some(match mode {
        "basic" | "digest" => (
            format!("{mode}Auth"),
            json!({ "type": "http", "scheme": mode }),
        ),
        "bearer" => (
            "bearerAuth".to_string(),
            json!({ "type": "http", "scheme": "bearer" }),
        ),
        "apikey" => {
            let place = if get("placement") == "queryparams" {
                "query"
            } else {
                "header"
            };
            let name = get("key");
            if name.is_empty() {
                return None;
            }
            (
                format!("apiKey_{name}"),
                json!({ "type": "apiKey", "name": name, "in": place }),
            )
        }
        "oauth2" => {
            let grant = get("grant_type");
            let flow = match grant {
                "password" => "password",
                "implicit" => "implicit",
                "authorization_code" => "authorizationCode",
                _ => "clientCredentials",
            };
            let mut details = json!({ "scopes": {} });
            if matches!(flow, "implicit" | "authorizationCode") {
                details["authorizationUrl"] = get("authorization_url").into();
            }
            if flow != "implicit" {
                details["tokenUrl"] = get("access_token_url").into();
            }
            for scope in get("scope").split_whitespace() {
                details["scopes"][scope] = "".into();
            }
            (
                format!("oauth2_{flow}"),
                json!({ "type": "oauth2", "flows": { flow: details } }),
            )
        }
        _ => return None,
    })
}
