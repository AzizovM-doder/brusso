//! YAML to [`Document`].

use serde_yaml_ng::{Mapping, Value};

use brusso_bru::{
    Block, Content, Document, Entry, Item, ListItem, MultipartField, Node, PartValue,
    Value as BruValue,
};

use super::{auth_keys, text_of, Kind, OAUTH2_KEYS, OAUTH2_PARAMS, PLACEMENTS, SETTINGS};

#[derive(Default)]
struct Builder {
    nodes: Vec<Node>,
}

impl Builder {
    fn push(&mut self, item: Item) {
        self.nodes.push(Node {
            blank_lines_before: usize::from(!self.nodes.is_empty()),
            item,
        });
    }

    fn block(&mut self, name: &str, content: Content) {
        self.push(Item::Block(Block {
            name: name.to_string(),
            content,
        }));
    }

    fn dict(&mut self, name: &str, entries: Vec<Entry>) {
        if !entries.is_empty() {
            self.block(name, Content::Dict(entries));
        }
    }

    fn text(&mut self, name: &str, text: String) {
        if !text.is_empty() {
            self.block(name, Content::Text(text));
        }
    }
}

fn entry(name: impl Into<String>, value: impl Into<String>, enabled: bool) -> Entry {
    let mut entry = Entry::new(name, value);
    entry.enabled = enabled;
    entry
}

fn items(value: Option<&Value>) -> impl Iterator<Item = &Mapping> {
    value
        .and_then(Value::as_sequence)
        .into_iter()
        .flatten()
        .filter_map(Value::as_mapping)
}

fn field(map: &Mapping, key: &str) -> String {
    map.get(key).map(text_of).unwrap_or_default()
}

fn enabled(map: &Mapping) -> bool {
    map.get("disabled").and_then(Value::as_bool) != Some(true)
}

fn rows(value: Option<&Value>) -> Vec<Entry> {
    items(value)
        .map(|row| entry(field(row, "name"), field(row, "value"), enabled(row)))
        .collect()
}

pub(super) fn document(root: &Mapping, kind: Kind) -> Document {
    let mut out = Builder::default();
    match kind {
        Kind::Request => request(&mut out, root),
        Kind::Folder | Kind::Collection => settings_file(&mut out, root, kind),
        Kind::Environment => environment(&mut out, root),
    }
    Document {
        nodes: out.nodes,
        crlf: false,
    }
}

fn request(out: &mut Builder, root: &Mapping) {
    let info = root.get("info").and_then(Value::as_mapping);
    let declared = info.map(|i| field(i, "type")).unwrap_or_default();
    let protocol = super::PROTOCOLS
        .into_iter()
        .find(|p| root.contains_key(*p))
        .unwrap_or(match declared.as_str() {
            "graphql" => "graphql",
            "grpc" => "grpc",
            "websocket" => "websocket",
            _ => "http",
        });

    let mut meta = Vec::new();
    if let Some(info) = info {
        if info.contains_key("name") {
            meta.push(entry("name", field(info, "name"), true));
        }
    }
    meta.push(entry("type", protocol, true));
    if let Some(info) = info {
        if info.contains_key("seq") {
            meta.push(entry("seq", field(info, "seq"), true));
        }
        if let Some(tags) = info.get("tags").and_then(Value::as_sequence) {
            let mut tags_entry = Entry::new("tags", "");
            tags_entry.value = BruValue::List(tags.iter().map(text_of).collect());
            meta.push(tags_entry);
        }
    }
    out.dict("meta", meta);

    if declared == "app" {
        // The meta block above says `http`; an App is not a request.
        if let Some(Item::Block(block)) = out.nodes.last_mut().map(|n| &mut n.item) {
            if let Content::Dict(entries) = &mut block.content {
                for e in entries.iter_mut().filter(|e| e.key == "type") {
                    e.value = BruValue::Text("app".to_string());
                }
            }
        }
        out.dict("app", vec![entry("code", field(root, "code"), true)]);
        return;
    }
    if let Some(app) = root.get("app").and_then(Value::as_mapping) {
        let mut entries = Vec::new();
        if app.get("enabled").and_then(Value::as_bool) == Some(true) {
            entries.push(entry("enabled", "true", true));
        }
        entries.push(entry("code", field(app, "code"), true));
        out.dict("app", entries);
    }

    let empty = Mapping::new();
    let section = root
        .get(protocol)
        .and_then(Value::as_mapping)
        .unwrap_or(&empty);
    let auth = section.get("auth");
    let mode = auth_mode(auth);
    match protocol {
        "grpc" => {
            let mut entries = vec![
                entry("url", field(section, "url"), true),
                entry("method", field(section, "method"), true),
                entry("body", "grpc", true),
                entry("auth", mode.clone(), true),
            ];
            for (key, name) in [("protoFilePath", "protoPath"), ("methodType", "methodType")] {
                if section.contains_key(key) {
                    entries.push(entry(name, field(section, key), true));
                }
            }
            out.dict("grpc", entries);
            out.dict("metadata", rows(section.get("metadata")));
            grpc_messages(out, section.get("message"));
        }
        "websocket" => {
            out.dict(
                "ws",
                vec![
                    entry("url", field(section, "url"), true),
                    entry("body", "ws", true),
                    entry("auth", mode.clone(), true),
                ],
            );
            out.dict("headers", rows(section.get("headers")));
            socket_messages(out, section.get("message"));
        }
        _ => {
            let method = match field(section, "method") {
                m if m.is_empty() => "GET".to_string(),
                m => m,
            };
            let lower = method.to_lowercase();
            let known = matches!(
                lower.as_str(),
                "get"
                    | "post"
                    | "put"
                    | "delete"
                    | "patch"
                    | "head"
                    | "options"
                    | "trace"
                    | "connect"
            );
            let mut entries = Vec::new();
            if !known {
                entries.push(entry("method", method, true));
            }
            entries.push(entry("url", field(section, "url"), true));
            let body = selected_body(section.get("body"));
            let body_mode = if protocol == "graphql" {
                "graphql"
            } else {
                body_mode(body)
            };
            entries.push(entry("body", body_mode, true));
            entries.push(entry("auth", mode.clone(), true));
            out.block(if known { &lower } else { "http" }, Content::Dict(entries));

            out.dict("headers", rows(section.get("headers")));
            for (kind, block) in [("query", "params:query"), ("path", "params:path")] {
                let entries = items(section.get("params"))
                    .filter(|p| (field(p, "type") == "path") == (kind == "path"))
                    .map(|p| entry(field(p, "name"), field(p, "value"), enabled(p)))
                    .collect();
                out.dict(block, entries);
            }
            if let Some(body) = body {
                write_body(out, body_mode, body);
            }
        }
    }
    auth_blocks(out, &mode, auth);

    let runtime = root
        .get("runtime")
        .and_then(Value::as_mapping)
        .unwrap_or(&empty);
    variables(out, runtime);
    let assertions = items(runtime.get("assertions"))
        .map(|a| {
            let operator = field(a, "operator");
            let value = field(a, "value");
            let text = if value.is_empty() {
                operator
            } else {
                format!("{operator} {value}")
            };
            entry(field(a, "expression"), text, enabled(a))
        })
        .collect();
    out.dict("assert", assertions);
    scripts(out, runtime);

    if let Some(settings) = root.get("settings").and_then(Value::as_mapping) {
        let entries = SETTINGS
            .into_iter()
            .filter_map(|key| {
                let value = settings.get(key)?;
                // `inherit` is the default, which leaving the key out gives.
                (value.as_str() != Some("inherit")).then(|| entry(key, text_of(value), true))
            })
            .collect();
        out.dict("settings", entries);
    }
    docs(out, root);
}

/// `message` is one text, or a list of `{title, message}`.
fn grpc_messages(out: &mut Builder, value: Option<&Value>) {
    let list: Vec<(String, String)> = match value {
        Some(Value::Sequence(_)) => items(value)
            .map(|item| (field(item, "title"), field(item, "message")))
            .collect(),
        Some(Value::String(text)) => vec![(String::new(), text.clone())],
        _ => Vec::new(),
    };
    for (title, content) in list {
        out.block(
            "body:grpc",
            Content::Dict(vec![
                entry("name", title, true),
                entry("content", content, true),
            ]),
        );
    }
}

/// `message` is one `{type, data}`, or a list of `{title, message}`.
fn socket_messages(out: &mut Builder, value: Option<&Value>) {
    let empty = Mapping::new();
    let list: Vec<(String, &Mapping)> = match value {
        Some(Value::Sequence(_)) => items(value)
            .map(|item| {
                let message = item.get("message").and_then(Value::as_mapping);
                (field(item, "title"), message.unwrap_or(&empty))
            })
            .collect(),
        Some(Value::Mapping(map)) => vec![(String::new(), map)],
        _ => Vec::new(),
    };
    for (title, message) in list {
        out.block(
            "body:ws",
            Content::Dict(vec![
                entry("name", title, true),
                entry("type", field(message, "type"), true),
                entry("content", field(message, "data"), true),
            ]),
        );
    }
}

fn settings_file(out: &mut Builder, root: &Mapping, kind: Kind) {
    let empty = Mapping::new();
    if kind == Kind::Folder {
        if let Some(info) = root.get("info").and_then(Value::as_mapping) {
            let meta = ["name", "seq"]
                .into_iter()
                .filter(|key| info.contains_key(*key))
                .map(|key| entry(key, field(info, key), true))
                .collect();
            out.dict("meta", meta);
        }
    }
    let request = root
        .get("request")
        .and_then(Value::as_mapping)
        .unwrap_or(&empty);
    out.dict("headers", rows(request.get("headers")));
    let auth = request.get("auth");
    let mode = auth_mode(auth);
    if auth.is_some() {
        out.dict("auth", vec![entry("mode", mode.clone(), true)]);
    }
    auth_blocks(out, &mode, auth);
    variables(out, request);
    scripts(out, request);
    docs(out, root);
}

fn external_secrets(out: &mut Builder, root: &Mapping) {
    let Some(external) = root.get("externalSecrets").and_then(Value::as_mapping) else {
        return;
    };
    let provider = field(external, "type");
    let Some(identifier) = crate::secrets::identifier(&provider) else {
        return;
    };
    let entries = items(external.get("variables"))
        .map(|row| entry(field(row, "name"), field(row, identifier), enabled(row)))
        .collect();
    out.dict(&format!("vars:externalsecrets:{provider}"), entries);
}

fn environment(out: &mut Builder, root: &Mapping) {
    external_secrets(out, root);
    let all: Vec<&Mapping> = items(root.get("variables")).collect();
    let secret = |v: &Mapping| v.get("secret").and_then(Value::as_bool) == Some(true);
    let variables = all
        .iter()
        .filter(|v| !secret(v))
        .map(|v| entry(field(v, "name"), field(v, "value"), enabled(v)))
        .collect();
    out.dict("vars", variables);
    let secrets: Vec<ListItem> = all
        .iter()
        .filter(|v| secret(v))
        .map(|v| ListItem {
            annotations: Vec::new(),
            name: field(v, "name"),
            enabled: enabled(v),
        })
        .collect();
    if !secrets.is_empty() {
        out.block("vars:secret", Content::List(secrets));
    }
    for key in ["extends", "color"] {
        if let Some(value) = root.get(key) {
            out.push(Item::Directive {
                key: key.to_string(),
                value: text_of(value),
            });
        }
    }
}

fn variables(out: &mut Builder, map: &Mapping) {
    out.dict("vars:pre-request", rows(map.get("variables")));
    let post = items(map.get("actions"))
        .filter(|a| field(a, "type") == "set-variable" && field(a, "phase") == "after-response")
        .filter_map(|a| {
            let variable = a.get("variable")?.as_mapping()?;
            let selector = a.get("selector")?.as_mapping()?;
            let mut name = field(variable, "name");
            if field(variable, "scope") == "request" {
                name = format!("@{name}");
            }
            Some(entry(name, field(selector, "expression"), enabled(a)))
        })
        .collect();
    out.dict("vars:post-response", post);
}

fn scripts(out: &mut Builder, map: &Mapping) {
    for (kind, block) in [
        ("before-request", "script:pre-request"),
        ("after-response", "script:post-response"),
        ("tests", "tests"),
    ] {
        let code = items(map.get("scripts"))
            .find(|s| field(s, "type") == kind)
            .map(|s| field(s, "code"))
            .unwrap_or_default();
        out.text(block, code);
    }
}

fn docs(out: &mut Builder, root: &Mapping) {
    let text = match root.get("docs") {
        Some(Value::Mapping(map)) => field(map, "content"),
        Some(other) => text_of(other),
        None => String::new(),
    };
    out.text("docs", text);
}

/// The body that is sent: the value itself, or the selected one of a list of
/// named variants.
fn selected_body(body: Option<&Value>) -> Option<&Mapping> {
    match body? {
        Value::Mapping(map) => Some(map),
        Value::Sequence(variants) => {
            let chosen = variants
                .iter()
                .find(|v| v.get("selected").and_then(Value::as_bool) == Some(true))
                .or_else(|| variants.first())?;
            chosen.get("body")?.as_mapping()
        }
        _ => None,
    }
}

fn body_mode(body: Option<&Mapping>) -> &'static str {
    match body.map(|b| field(b, "type")).unwrap_or_default().as_str() {
        "json" => "json",
        "text" => "text",
        "xml" => "xml",
        "sparql" => "sparql",
        "form-urlencoded" => "formUrlEncoded",
        "multipart-form" => "multipartForm",
        "file" => "file",
        _ => "none",
    }
}

fn write_body(out: &mut Builder, mode: &str, body: &Mapping) {
    match mode {
        "json" | "text" | "xml" | "sparql" => {
            out.text(&format!("body:{mode}"), field(body, "data"))
        }
        "graphql" => {
            out.text("body:graphql", field(body, "query"));
            out.text("body:graphql:vars", field(body, "variables"));
        }
        "formUrlEncoded" => out.dict("body:form-urlencoded", rows(body.get("data"))),
        "multipartForm" => {
            let entries = items(body.get("data"))
                .map(|part| {
                    let value = part.get("value");
                    let value = if field(part, "type") == "file" {
                        PartValue::Files(match value {
                            Some(Value::Sequence(paths)) => paths.iter().map(text_of).collect(),
                            Some(path) => vec![text_of(path)],
                            None => Vec::new(),
                        })
                    } else {
                        PartValue::Text(value.map(text_of).unwrap_or_default())
                    };
                    let content_type = field(part, "contentType");
                    MultipartField {
                        name: field(part, "name"),
                        value,
                        content_type: (!content_type.is_empty()).then_some(content_type),
                        enabled: enabled(part),
                    }
                    .to_entry(None)
                })
                .collect();
            out.dict("body:multipart-form", entries);
        }
        "file" => {
            let entries = items(body.get("data"))
                .map(|file| {
                    let content_type = field(file, "contentType");
                    MultipartField {
                        name: "file".to_string(),
                        value: PartValue::Files(vec![field(file, "filePath")]),
                        content_type: (!content_type.is_empty()).then_some(content_type),
                        enabled: file.get("selected").and_then(Value::as_bool) != Some(false),
                    }
                    .to_entry(None)
                })
                .collect();
            out.dict("body:file", entries);
        }
        _ => {}
    }
}

fn auth_mode(auth: Option<&Value>) -> String {
    match auth {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Mapping(map)) => match field(map, "type") {
            t if t.is_empty() => "none".to_string(),
            t => t,
        },
        _ => "none".to_string(),
    }
}

fn auth_blocks(out: &mut Builder, mode: &str, auth: Option<&Value>) {
    let Some(map) = auth.and_then(Value::as_mapping) else {
        return;
    };
    if mode == "oauth2" {
        return oauth2(out, map);
    }
    let entries = auth_keys(mode)
        .iter()
        .filter_map(|(bru, yml)| {
            let value = map.get(*yml)?;
            let text = match (*bru, value) {
                ("private_key", Value::Mapping(key)) if field(key, "type") == "file" => {
                    format!("@file({})", field(key, "value"))
                }
                ("private_key", Value::Mapping(key)) => field(key, "value"),
                ("placement", value) if mode == "apikey" && text_of(value) == "query" => {
                    "queryparams".to_string()
                }
                (_, value) => text_of(value),
            };
            Some(entry(*bru, text, true))
        })
        .collect();
    out.dict(&format!("auth:{mode}"), entries);
}

fn oauth2(out: &mut Builder, map: &Mapping) {
    let at = |path: &[&str]| {
        let (last, folders) = path.split_last()?;
        let mut map = map;
        for folder in folders {
            map = map.get(*folder)?.as_mapping()?;
        }
        map.get(*last)
    };
    let mut entries: Vec<Entry> = OAUTH2_KEYS
        .iter()
        .filter_map(|(bru, path)| {
            let mut text = text_of(at(path)?);
            if *bru == "grant_type" && text == "resource_owner_password_credentials" {
                text = "password".to_string();
            }
            Some(entry(*bru, text, true))
        })
        .collect();
    if let Some(pkce) = map.get("pkce").and_then(Value::as_mapping) {
        let on = pkce.get("disabled").and_then(Value::as_bool) != Some(true);
        entries.push(entry("pkce", on.to_string(), true));
    }
    if let Some(placement) = at(&["tokenConfig", "placement"]).and_then(Value::as_mapping) {
        if let Some(prefix) = placement.get("header") {
            entries.push(entry("token_placement", "header", true));
            entries.push(entry("token_header_prefix", text_of(prefix), true));
        } else if let Some(key) = placement.get("query") {
            entries.push(entry("token_placement", "url", true));
            entries.push(entry("token_query_key", text_of(key), true));
        }
    }
    out.dict("auth:oauth2", entries);

    let empty = Mapping::new();
    let extra = map
        .get("additionalParameters")
        .and_then(Value::as_mapping)
        .unwrap_or(&empty);
    for (part, list) in OAUTH2_PARAMS {
        for (placement, spelled) in PLACEMENTS {
            let entries = items(extra.get(list))
                .filter(|p| field(p, "placement") == spelled)
                .map(|p| entry(field(p, "name"), field(p, "value"), true))
                .collect();
            out.dict(
                &format!("auth:oauth2:additional_params:{part}:{placement}"),
                entries,
            );
        }
    }
}
