//! Insomnia exports: version 4 (`resources`, JSON or YAML) and version 5
//! (`collection.insomnia.rest/5.0`). Follows what Bruno's importer takes over.

use brusso_bru::{Document, KeyValue, MultipartField, PartValue};
use serde_json::Value;

use super::{blank, blank_request, row, set_auth, text_of, Collection, Environment, Node};
use crate::draft::{self, MultipartRow};

/// How deep an environment value or a folder is followed.
const MAX_LEVELS: usize = 16;

pub(super) fn recognizes(value: &Value) -> bool {
    text(value, "type").starts_with("collection.insomnia.rest/5")
        || value.get("__export_format").is_some() && value.get("resources").is_some()
}

fn text(value: &Value, key: &str) -> String {
    value.get(key).map(text_of).unwrap_or_default()
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// `{{ _.name }}` is `{{name}}` elsewhere.
fn plain(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(open) = rest.find("{{") {
        let Some(length) = rest[open..].find("}}") else {
            break;
        };
        out.push_str(&rest[..open]);
        let name = rest[open + 2..open + length].trim();
        let name = name.strip_prefix("_.").unwrap_or(name);
        out.push_str("{{");
        out.push_str(name);
        out.push_str("}}");
        rest = &rest[open + length + 2..];
    }
    out.push_str(rest);
    out
}

fn filled(value: &Value, key: &str) -> String {
    plain(&text(value, key))
}

fn rows(items: &[Value]) -> Vec<KeyValue> {
    items
        .iter()
        .map(|item| {
            let off = item.get("disabled").and_then(Value::as_bool) == Some(true);
            row(text(item, "name"), filled(item, "value"), !off)
        })
        .filter(|r| !r.name.is_empty())
        .collect()
}

fn request_of(name: &str, request: &Value) -> Document {
    let mut doc = blank_request(name);
    let method = text(request, "method").trim().to_uppercase();
    if !method.is_empty() {
        draft::set_method(&mut doc, &method);
    }
    draft::set_url(&mut doc, &filled(request, "url"));
    for (block, key) in [
        ("headers", "headers"),
        ("params:query", "parameters"),
        ("params:path", "pathParameters"),
    ] {
        let found = rows(list(request, key));
        if !found.is_empty() {
            draft::set_rows(&mut doc, block, &found);
        }
    }
    let auth = request.get("authentication").cloned().unwrap_or_default();
    match text(&auth, "type").as_str() {
        "basic" => set_auth(
            &mut doc,
            true,
            "basic",
            &[
                ("username", filled(&auth, "username")),
                ("password", filled(&auth, "password")),
            ],
        ),
        "bearer" => set_auth(
            &mut doc,
            true,
            "bearer",
            &[("token", filled(&auth, "token"))],
        ),
        _ => {}
    }
    body_of(&mut doc, request.get("body").unwrap_or(&Value::Null));
    doc
}

fn body_of(doc: &mut Document, body: &Value) {
    let full = text(body, "mimeType");
    let mime = full.split(';').next().unwrap_or_default().trim();
    let written = filled(body, "text").replace("\r\n", "\n");
    let raw = match mime {
        "application/json" => Some("json"),
        "text/xml" | "application/xml" => Some("xml"),
        "text/plain" => Some("text"),
        "" if !written.is_empty() => Some("text"),
        _ => None,
    };
    if let Some(mode) = raw {
        draft::set_body_mode(doc, mode);
        draft::set_body(doc, mode, &written);
        return;
    }
    match mime {
        "application/x-www-form-urlencoded" => {
            draft::set_body_mode(doc, "formUrlEncoded");
            draft::set_rows(doc, "body:form-urlencoded", &rows(list(body, "params")));
        }
        "multipart/form-data" => {
            let parts: Vec<MultipartRow> = list(body, "params")
                .iter()
                .filter(|part| !text(part, "name").is_empty())
                .map(|part| {
                    let value = if text(part, "type") == "file" {
                        PartValue::Files(vec![text(part, "fileName")])
                    } else {
                        PartValue::Text(filled(part, "value"))
                    };
                    MultipartRow {
                        original: None,
                        field: MultipartField {
                            name: text(part, "name"),
                            value,
                            content_type: None,
                            enabled: part.get("disabled").and_then(Value::as_bool) != Some(true),
                        },
                    }
                })
                .collect();
            draft::set_body_mode(doc, "multipartForm");
            draft::set_multipart(doc, &parts);
        }
        "application/graphql" => {
            let graphql: Value = serde_json::from_str(&text(body, "text")).unwrap_or_default();
            let variables = match graphql.get("variables") {
                Some(Value::Null) | None => String::new(),
                Some(Value::String(text)) => text.clone(),
                Some(other) => serde_json::to_string_pretty(other).unwrap_or_default(),
            };
            draft::set_field(doc, "meta", "type", "graphql");
            draft::set_body_mode(doc, "graphql");
            draft::set_text(doc, "body:graphql", &filled(&graphql, "query"));
            draft::set_text(doc, "body:graphql:vars", &variables);
        }
        _ => {}
    }
}

/// `{"a": {"b": 1}}` gives the variable `a.b`.
fn flatten(value: &Value, name: &str, depth: usize, out: &mut Vec<(String, String)>) {
    match value {
        Value::Object(map) if depth < MAX_LEVELS => {
            for (key, inner) in map {
                let name = if name.is_empty() {
                    key.clone()
                } else {
                    format!("{name}.{key}")
                };
                flatten(inner, &name, depth + 1, out);
            }
        }
        Value::Array(items) if depth < MAX_LEVELS => {
            for (index, inner) in items.iter().enumerate() {
                flatten(inner, &format!("{name}[{index}]"), depth + 1, out);
            }
        }
        _ if name.is_empty() => {}
        other => out.push((name.to_string(), text_of(other))),
    }
}

/// An environment of `base`'s values with `own` ones over them.
fn environment(name: String, base: &Value, own: &Value) -> Environment {
    let mut values = Vec::new();
    flatten(base, "", 0, &mut values);
    let mut over = Vec::new();
    flatten(own, "", 0, &mut over);
    for (name, value) in over {
        match values.iter_mut().find(|(n, _)| *n == name) {
            Some(found) => found.1 = value,
            None => values.push((name, value)),
        }
    }
    Environment {
        name,
        variables: values
            .into_iter()
            .map(|(name, value)| row(name, plain(&value), true))
            .collect(),
        secrets: Vec::new(),
    }
}

/// The base environment and each one under it, which inherits its values.
fn environments<'a>(
    base: Option<&Value>,
    subs: impl Iterator<Item = &'a Value>,
) -> Vec<Environment> {
    let named = |value: &Value, number: usize| {
        let name = text(value, "name");
        if name.trim().is_empty() {
            format!("Environment {number}")
        } else {
            name.trim().to_string()
        }
    };
    let data = base.and_then(|b| b.get("data")).unwrap_or(&Value::Null);
    let mut found: Vec<Environment> = base
        .map(|b| environment(named(b, 1), &Value::Null, data))
        .into_iter()
        .collect();
    for sub in subs {
        let own = sub.get("data").unwrap_or(&Value::Null);
        found.push(environment(named(sub, found.len() + 1), data, own));
    }
    found
}

fn folder(name: String, items: Vec<Node>) -> Node {
    Node::Folder {
        name,
        settings: blank(),
        items,
    }
}

fn named(item: &Value, fallback: &str) -> String {
    let name = text(item, "name");
    if name.trim().is_empty() {
        fallback.to_string()
    } else {
        name
    }
}

fn v5_items(source: &[Value], depth: usize) -> Vec<Node> {
    source
        .iter()
        .filter_map(|item| {
            if item.get("method").is_some() && item.get("url").is_some() {
                let name = named(item, "Untitled Request");
                Some(Node::Request {
                    doc: request_of(&name, item),
                    name,
                })
            } else if item.get("children").is_some() && depth < MAX_LEVELS {
                Some(folder(
                    named(item, "Untitled Folder"),
                    v5_items(list(item, "children"), depth + 1),
                ))
            } else {
                None
            }
        })
        .collect()
}

/// The folders, then the requests, whose parent is `parent`.
fn v4_items(resources: &[Value], parent: &str, depth: usize) -> Vec<Node> {
    let children = |kind: &'static str| {
        resources
            .iter()
            .filter(move |r| text(r, "_type") == kind && text(r, "parentId") == parent)
    };
    let mut items = Vec::new();
    if depth < MAX_LEVELS {
        for group in children("request_group") {
            let inside = v4_items(resources, &text(group, "_id"), depth + 1);
            items.push(folder(named(group, "Untitled Folder"), inside));
        }
    }
    for request in children("request") {
        let name = named(request, "Untitled Request");
        items.push(Node::Request {
            doc: request_of(&name, request),
            name,
        });
    }
    items
}

pub(super) fn import(value: &Value) -> Result<Collection, String> {
    let (name, items, environments) = if value.get("resources").is_some() {
        let resources = list(value, "resources");
        let workspace = resources
            .iter()
            .find(|r| text(r, "_type") == "workspace")
            .ok_or("the Insomnia export has no collection")?;
        let id = text(workspace, "_id");
        let all = || {
            resources
                .iter()
                .filter(|r| text(r, "_type") == "environment")
        };
        let base = all().find(|e| text(e, "parentId") == id);
        let subs = all().filter(|e| text(e, "parentId") != id);
        (
            text(workspace, "name"),
            v4_items(resources, &id, 0),
            environments(base, subs),
        )
    } else {
        let base = value.get("environments").filter(|e| e.is_object());
        let subs = base.map(|b| list(b, "subEnvironments")).unwrap_or_default();
        (
            text(value, "name"),
            v5_items(list(value, "collection"), 0),
            environments(base, subs.iter()),
        )
    };
    Ok(Collection {
        name: if name.trim().is_empty() {
            "Untitled Collection".to_string()
        } else {
            name
        },
        settings: blank(),
        items,
        environments,
        warnings: Vec::new(),
    })
}
