//! Puts what was edited into the YAML tree the file was read from.

use std::collections::BTreeSet;

use serde_yaml_ng::{Mapping, Value};

use brusso_bru::{KeyValue, MultipartField, PartValue};

use super::model::{Body, Model};
use super::{auth_keys, text_of, Kind, OAUTH2_KEYS, OAUTH2_PARAMS};
use crate::protocols::Message;

/// Where Bruno puts each key, so that new ones land in the usual place.
const TOP: &[&str] = &[
    "opencollection",
    "info",
    "http",
    "graphql",
    "grpc",
    "websocket",
    "name",
    "extends",
    "color",
    "variables",
    "config",
    "request",
    "runtime",
    "settings",
    "examples",
    "docs",
    "bundled",
    "extensions",
];
const INFO: &[&str] = &["name", "type", "seq", "tags"];
const SECTION: &[&str] = &[
    "method",
    "url",
    "methodType",
    "protoFilePath",
    "headers",
    "metadata",
    "params",
    "body",
    "auth",
    "message",
];
const REQUEST: &[&str] = &["headers", "auth", "variables", "actions", "scripts"];
const RUNTIME: &[&str] = &["variables", "scripts", "assertions", "actions"];
const ROW: &[&str] = &["secret", "name", "value", "type", "disabled", "description"];
const PART: &[&str] = &["name", "type", "value", "contentType", "disabled"];

/// Sets or removes `key`, keeping a new one in Bruno's order.
fn set(map: &mut Mapping, key: &str, value: Option<Value>, order: &[&str]) {
    let Some(value) = value else {
        map.shift_remove(key);
        return;
    };
    if let Some(slot) = map.get_mut(key) {
        *slot = value;
        return;
    }
    let rank = |k: &Value| k.as_str().and_then(|k| order.iter().position(|o| *o == k));
    let new_rank = order.iter().position(|o| *o == key);
    let at = new_rank.and_then(|new| map.keys().position(|k| rank(k).is_some_and(|r| r > new)));
    let mut entries: Vec<(Value, Value)> = std::mem::take(map).into_iter().collect();
    entries.insert(at.unwrap_or(entries.len()), (Value::from(key), value));
    *map = entries.into_iter().collect();
}

/// Runs `edit` on the mapping under `key`, creating it when needed and
/// removing it when it ends up empty.
fn within(map: &mut Mapping, key: &str, order: &[&str], edit: impl FnOnce(&mut Mapping)) {
    let existed = map.contains_key(key);
    let mut child = map
        .get(key)
        .and_then(Value::as_mapping)
        .cloned()
        .unwrap_or_default();
    edit(&mut child);
    if child.is_empty() {
        if existed {
            map.shift_remove(key);
        }
    } else {
        set(map, key, Some(Value::Mapping(child)), order);
    }
}

fn text(value: &str) -> Option<Value> {
    (!value.is_empty()).then(|| Value::from(value))
}

/// A number or boolean where the text is one.
fn scalar(value: &str) -> Value {
    match value {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        _ => match value.parse::<u64>() {
            Ok(number) => number.into(),
            Err(_) => value.into(),
        },
    }
}

fn list(map: &Mapping, key: &str) -> Vec<Value> {
    map.get(key)
        .and_then(Value::as_sequence)
        .cloned()
        .unwrap_or_default()
}

fn set_list(map: &mut Mapping, key: &str, items: Vec<Value>, order: &[&str]) {
    let value = (!items.is_empty()).then_some(Value::Sequence(items));
    set(map, key, value, order);
}

pub(super) fn set_examples(root: &mut Mapping, items: Vec<Value>) {
    set_list(root, "examples", items, TOP);
}

/// New rows written over the old ones: a row keeps the old item it came from,
/// with everything Brusso does not model, matched by `same` or, when as many
/// rows as before, by position.
fn merge<T>(
    old: &[Value],
    new: &[T],
    same: impl Fn(&Mapping, &T) -> bool,
    apply: impl Fn(&mut Mapping, &T),
) -> Vec<Value> {
    let mut old: Vec<Option<Mapping>> = old.iter().map(|v| v.as_mapping().cloned()).collect();
    let matched: Vec<Option<usize>> = {
        let mut used = vec![false; old.len()];
        new.iter()
            .enumerate()
            .map(|(i, row)| {
                let fits = |j: usize, used: &[bool]| {
                    !used[j] && old[j].as_ref().is_some_and(|m| same(m, row))
                };
                let found = if i < old.len() && fits(i, &used) {
                    Some(i)
                } else {
                    (0..old.len()).find(|&j| fits(j, &used))
                };
                if let Some(j) = found {
                    used[j] = true;
                }
                found
            })
            .collect()
    };
    let positional = old.len() == new.len();
    new.iter()
        .zip(&matched)
        .enumerate()
        .map(|(i, (row, found))| {
            let base = match found {
                Some(j) => old[*j].take(),
                None if positional && !matched.contains(&Some(i)) => old[i].take(),
                None => None,
            };
            let mut item = base.unwrap_or_default();
            apply(&mut item, row);
            Value::Mapping(item)
        })
        .collect()
}

fn disabled(item: &mut Mapping, enabled: bool, order: &[&str]) {
    set(
        item,
        "disabled",
        (!enabled).then_some(Value::Bool(true)),
        order,
    );
}

/// Sets the text of a value, leaving a typed one (`{type, data}`) typed.
fn value_text(item: &mut Mapping, key: &str, value: &str, order: &[&str]) {
    match item.get(key) {
        Some(old) if text_of(old).trim() == value => {}
        Some(Value::Mapping(typed)) if typed.contains_key("data") => {
            let mut typed = typed.clone();
            typed.insert("data".into(), value.into());
            set(item, key, Some(Value::Mapping(typed)), order);
        }
        _ => set(item, key, Some(value.into()), order),
    }
}

fn named(item: &Mapping, key: &str, name: &str) -> bool {
    item.get(key).map(text_of).is_some_and(|n| n.trim() == name)
}

fn row(item: &mut Mapping, pair: &KeyValue) {
    if !named(item, "name", &pair.name) {
        set(item, "name", Some(pair.name.as_str().into()), ROW);
    }
    value_text(item, "value", &pair.value, ROW);
    disabled(item, pair.enabled, ROW);
}

fn rows(map: &mut Mapping, key: &str, new: &[KeyValue], order: &[&str]) {
    let items = merge(
        &list(map, key),
        new,
        |item, pair| named(item, "name", &pair.name),
        row,
    );
    set_list(map, key, items, order);
}

pub(super) fn patch(root: &mut Mapping, kind: Kind, old: &Model, new: &Model) {
    match kind {
        Kind::Request => request(root, old, new),
        Kind::Folder | Kind::Collection => settings_file(root, kind, old, new),
        Kind::Environment => environment(root, old, new),
    }
}

fn info(root: &mut Mapping, old: &Model, new: &Model) {
    if old.name != new.name {
        within(root, "info", TOP, |info| {
            set(info, "name", new.name.as_deref().map(Value::from), INFO)
        });
    }
    if old.seq != new.seq {
        within(root, "info", TOP, |info| {
            set(info, "seq", new.seq.as_deref().map(scalar), INFO)
        });
    }
}

fn app(root: &mut Mapping, old: &Model, new: &Model) {
    if (&old.app_code, old.app_enabled) == (&new.app_code, new.app_enabled) {
        return;
    }
    if new.protocol == "app" {
        let code = Some(Value::from(new.app_code.as_str()));
        set(root, "code", code, TOP);
    } else if new.app_code.is_empty() && !new.app_enabled {
        root.shift_remove("app");
    } else {
        within(root, "app", TOP, |app| {
            let enabled = new.app_enabled.then(|| Value::from(true));
            set(app, "enabled", enabled, &["enabled", "code"]);
            set(app, "code", text(&new.app_code), &["enabled", "code"]);
        });
    }
}

fn request(root: &mut Mapping, old: &Model, new: &Model) {
    info(root, old, new);
    app(root, old, new);
    if new.protocol == "app" {
        return;
    }
    if old.tags != new.tags {
        within(root, "info", TOP, |info| {
            let tags = new.tags.iter().map(|t| Value::from(t.as_str())).collect();
            set_list(info, "tags", tags, INFO)
        });
    }
    if old.protocol != new.protocol {
        within(root, "info", TOP, |info| {
            set(info, "type", Some(new.protocol.as_str().into()), INFO)
        });
        // The section is named after the protocol.
        let section = root.shift_remove(old.protocol.as_str());
        set(root, &new.protocol, section, TOP);
    }
    within(root, &new.protocol, TOP, |section| {
        if old.method != new.method && new.protocol != "websocket" {
            set(section, "method", text(&new.method), SECTION);
        }
        if old.url != new.url {
            set(section, "url", Some(new.url.as_str().into()), SECTION);
        }
        if old.method_type != new.method_type {
            set(section, "methodType", text(&new.method_type), SECTION);
        }
        if old.proto != new.proto {
            set(section, "protoFilePath", text(&new.proto), SECTION);
        }
        if old.headers != new.headers {
            let key = if new.protocol == "grpc" {
                "metadata"
            } else {
                "headers"
            };
            rows(section, key, &new.headers, SECTION);
        }
        if old.query != new.query || old.path != new.path {
            params(section, new);
        }
        if old.body_mode != new.body_mode || old.body != new.body {
            body(section, old, new);
        }
        auth(section, old, new, SECTION);
        if old.messages != new.messages {
            if new.protocol == "grpc" {
                grpc_messages(section, &new.messages);
            } else {
                messages(section, &new.messages);
            }
        }
    });
    within(root, "runtime", TOP, |runtime| {
        variables(runtime, old, new, RUNTIME);
        if old.assertions != new.assertions {
            assertions(runtime, &new.assertions);
        }
        scripts(runtime, old, new, RUNTIME);
    });
    if old.settings != new.settings {
        within(root, "settings", TOP, |settings| {
            let keys: BTreeSet<&String> = old.settings.keys().chain(new.settings.keys()).collect();
            for key in keys {
                if old.settings.get(key) != new.settings.get(key) {
                    let value = new.settings.get(key).map(|v| scalar(v));
                    set(settings, key, value, super::SETTINGS.as_slice());
                }
            }
        });
    }
    if old.docs != new.docs {
        docs(root, &new.docs, false);
    }
}

/// Writes the messages of a WebSocket request, keeping which one was selected.
fn messages(section: &mut Mapping, new: &[Message]) {
    let old = list(section, "message");
    let items = new
        .iter()
        .enumerate()
        .map(|(index, message)| {
            let mut body = Mapping::new();
            body.insert("type".into(), message.kind.as_str().into());
            body.insert("data".into(), message.content.as_str().into());
            let mut item = old
                .get(index)
                .and_then(Value::as_mapping)
                .cloned()
                .unwrap_or_default();
            item.insert("title".into(), message.name.as_str().into());
            item.entry("selected".into())
                .or_insert_with(|| (index == 0).into());
            item.insert("message".into(), Value::Mapping(body));
            Value::Mapping(item)
        })
        .collect();
    set_list(section, "message", items, SECTION);
}

fn grpc_messages(section: &mut Mapping, new: &[Message]) {
    let items = new
        .iter()
        .map(|message| {
            let mut item = Mapping::new();
            item.insert("title".into(), message.name.as_str().into());
            item.insert("message".into(), message.content.as_str().into());
            Value::Mapping(item)
        })
        .collect();
    set_list(section, "message", items, SECTION);
}

fn settings_file(root: &mut Mapping, kind: Kind, old: &Model, new: &Model) {
    if kind == Kind::Folder {
        info(root, old, new);
    }
    within(root, "request", TOP, |request| {
        if old.headers != new.headers {
            rows(request, "headers", &new.headers, REQUEST);
        }
        auth(request, old, new, REQUEST);
        variables(request, old, new, REQUEST);
        scripts(request, old, new, REQUEST);
    });
    if old.docs != new.docs {
        docs(root, &new.docs, true);
    }
}

fn external_secrets(root: &mut Mapping, old: &Model, new: &Model) {
    if old.external == new.external {
        return;
    }
    let found = new
        .external
        .as_ref()
        .and_then(|external| Some((external, crate::secrets::identifier(&external.provider)?)));
    let Some((external, identifier)) = found else {
        root.shift_remove("externalSecrets");
        return;
    };
    within(root, "externalSecrets", TOP, |section| {
        set(
            section,
            "type",
            Some(Value::from(external.provider.as_str())),
            &["type", "variables"],
        );
        let rows = external
            .entries
            .iter()
            .map(|row| {
                let mut item = Mapping::new();
                item.insert("name".into(), row.name.as_str().into());
                item.insert(identifier.into(), row.value.as_str().into());
                if !row.enabled {
                    item.insert("disabled".into(), true.into());
                }
                Value::Mapping(item)
            })
            .collect();
        set_list(section, "variables", rows, &["type", "variables"]);
    });
}

fn environment(root: &mut Mapping, old: &Model, new: &Model) {
    external_secrets(root, old, new);
    if old.extends != new.extends {
        set(
            root,
            "extends",
            new.extends.as_deref().map(Value::from),
            TOP,
        );
    }
    if old.color != new.color {
        set(root, "color", new.color.as_deref().map(Value::from), TOP);
    }
    if old.variables == new.variables && old.secrets == new.secrets {
        return;
    }
    let is_secret = |item: &Mapping| item.get("secret").and_then(Value::as_bool) == Some(true);
    let wanted: Vec<(bool, &KeyValue)> = new
        .variables
        .iter()
        .map(|v| (false, v))
        .chain(new.secrets.iter().map(|v| (true, v)))
        .collect();
    let items = merge(
        &list(root, "variables"),
        &wanted,
        |item, (secret, pair)| is_secret(item) == *secret && named(item, "name", &pair.name),
        |item, (secret, pair)| {
            if *secret {
                set(item, "secret", Some(true.into()), ROW);
                set(item, "name", Some(pair.name.as_str().into()), ROW);
                set(item, "value", None, ROW);
                disabled(item, pair.enabled, ROW);
            } else {
                set(item, "secret", None, ROW);
                row(item, pair);
            }
        },
    );
    set_list(root, "variables", items, TOP);
}

fn params(section: &mut Mapping, new: &Model) {
    let wanted: Vec<(&str, &KeyValue)> = new
        .query
        .iter()
        .map(|p| ("query", p))
        .chain(new.path.iter().map(|p| ("path", p)))
        .collect();
    let items = merge(
        &list(section, "params"),
        &wanted,
        |item, (kind, pair)| {
            named(item, "name", &pair.name) && (named(item, "type", "path") == (*kind == "path"))
        },
        |item, (kind, pair)| {
            if !named(item, "name", &pair.name) {
                set(item, "name", Some(pair.name.as_str().into()), ROW);
            }
            value_text(item, "value", &pair.value, ROW);
            set(item, "type", Some((*kind).into()), ROW);
            disabled(item, pair.enabled, ROW);
        },
    );
    set_list(section, "params", items, SECTION);
}

fn body(section: &mut Mapping, old: &Model, new: &Model) {
    // Named variants: the edit goes into the selected one.
    if let Some(Value::Sequence(variants)) = section.get("body") {
        if new.body_mode == "none" {
            return;
        }
        let mut variants = variants.clone();
        let index = variants
            .iter()
            .position(|v| v.get("selected").and_then(Value::as_bool) == Some(true))
            .unwrap_or(0);
        if let Some(Value::Mapping(variant)) = variants.get_mut(index) {
            let mut holder = variant.clone();
            single_body(&mut holder, old, new);
            *variant = holder;
        }
        set(section, "body", Some(Value::Sequence(variants)), SECTION);
        return;
    }
    single_body(section, old, new);
}

fn single_body(holder: &mut Mapping, old: &Model, new: &Model) {
    let mut body = if old.body_mode == new.body_mode {
        holder
            .get("body")
            .and_then(Value::as_mapping)
            .cloned()
            .unwrap_or_default()
    } else {
        Mapping::new()
    };
    const BODY: &[&str] = &["type", "data", "query", "variables"];
    if let Body::Graphql { query, variables } = &new.body {
        set(&mut body, "query", text(query), BODY);
        set(&mut body, "variables", text(variables), BODY);
        let value = (!body.is_empty()).then_some(Value::Mapping(body));
        set(holder, "body", value, SECTION);
        return;
    }
    let kind = match new.body_mode.as_str() {
        "formUrlEncoded" => "form-urlencoded",
        "multipartForm" => "multipart-form",
        mode @ ("json" | "text" | "xml" | "sparql" | "file") => mode,
        _ => {
            holder.shift_remove("body");
            return;
        }
    };
    set(&mut body, "type", Some(kind.into()), BODY);
    match &new.body {
        Body::Text(data) => set(&mut body, "data", Some(data.as_str().into()), BODY),
        Body::Form(pairs) => rows(&mut body, "data", pairs, BODY),
        Body::Parts(parts) => {
            let items = merge(
                &list(&body, "data"),
                parts,
                |item, part| named(item, "name", &part.name),
                multipart,
            );
            set_list(&mut body, "data", items, BODY);
        }
        Body::Files(files) => {
            const FILE: &[&str] = &["filePath", "contentType", "selected"];
            let items = merge(
                &list(&body, "data"),
                files,
                |item, file| named(item, "filePath", &path_of(file)),
                |item, file| {
                    set(item, "filePath", Some(path_of(file).into()), FILE);
                    let content_type = file.content_type.as_deref().unwrap_or_default();
                    set(item, "contentType", Some(content_type.into()), FILE);
                    set(item, "selected", Some(file.enabled.into()), FILE);
                },
            );
            set_list(&mut body, "data", items, BODY);
        }
        Body::None | Body::Graphql { .. } => {}
    }
    set(holder, "body", Some(Value::Mapping(body)), SECTION);
}

fn path_of(file: &MultipartField) -> String {
    match &file.value {
        PartValue::Files(paths) => paths.first().cloned().unwrap_or_default(),
        PartValue::Text(text) => text.clone(),
    }
}

fn multipart(item: &mut Mapping, part: &MultipartField) {
    set(item, "name", Some(part.name.as_str().into()), PART);
    match &part.value {
        PartValue::Text(value) => {
            set(item, "type", Some("text".into()), PART);
            value_text(item, "value", value, PART);
        }
        PartValue::Files(paths) => {
            set(item, "type", Some("file".into()), PART);
            let paths = paths.iter().map(|p| Value::from(p.as_str())).collect();
            set(item, "value", Some(Value::Sequence(paths)), PART);
        }
    }
    set(
        item,
        "contentType",
        part.content_type.as_deref().map(Value::from),
        PART,
    );
    disabled(item, part.enabled, PART);
}

/// Sets or removes the value at `path`, folders included.
fn set_at(map: &mut Mapping, path: &[&str], value: Option<Value>) {
    match path {
        [] => {}
        [key] => set(map, key, value, &[]),
        [folder, rest @ ..] => within(map, folder, &[], |child| set_at(child, rest, value)),
    }
}

fn auth(holder: &mut Mapping, old: &Model, new: &Model, order: &[&str]) {
    if old.auth_mode == new.auth_mode && old.auth == new.auth && old.auth_params == new.auth_params
    {
        return;
    }
    match new.auth_mode.as_str() {
        "" | "none" => {
            holder.shift_remove("auth");
            return;
        }
        "inherit" => {
            set(holder, "auth", Some("inherit".into()), order);
            return;
        }
        _ => {}
    }
    let kept = (old.auth_mode == new.auth_mode)
        .then(|| holder.get("auth").and_then(Value::as_mapping).cloned())
        .flatten();
    let fresh = kept.is_none();
    let mut auth = kept.unwrap_or_default();
    set(
        &mut auth,
        "type",
        Some(new.auth_mode.as_str().into()),
        &["type"],
    );
    let changed = |key: &str| fresh || old.auth.get(key) != new.auth.get(key);
    let value = |key: &str| new.auth.get(key).map(String::as_str);

    if new.auth_mode == "oauth2" {
        for (bru, path) in OAUTH2_KEYS {
            if !changed(bru) {
                continue;
            }
            let yaml = value(bru).map(|v| match *bru {
                "grant_type" if v == "password" => "resource_owner_password_credentials".into(),
                "auto_fetch_token" | "auto_refresh_token" => scalar(v),
                _ => Value::from(v),
            });
            set_at(&mut auth, path, yaml);
        }
        if changed("pkce") {
            let pkce = value("pkce").map(|on| {
                let mut map = Mapping::new();
                if on != "true" {
                    map.insert("disabled".into(), true.into());
                }
                Value::Mapping(map)
            });
            set(&mut auth, "pkce", pkce, &[]);
        }
        if ["token_placement", "token_header_prefix", "token_query_key"]
            .into_iter()
            .any(changed)
        {
            let placement = value("token_placement").map(|placement| {
                let (key, text) = if placement == "header" {
                    ("header", value("token_header_prefix"))
                } else {
                    ("query", value("token_query_key"))
                };
                let mut map = Mapping::new();
                map.insert(key.into(), text.unwrap_or_default().into());
                Value::Mapping(map)
            });
            set_at(&mut auth, &["tokenConfig", "placement"], placement);
        }
        if fresh || old.auth_params != new.auth_params {
            within(&mut auth, "additionalParameters", &[], |extra| {
                for (_, key) in OAUTH2_PARAMS {
                    let items = new
                        .auth_params
                        .iter()
                        .filter(|p| p.list == key)
                        .map(|p| {
                            super::pairs([
                                ("name", p.name.as_str().into()),
                                ("placement", p.placement.into()),
                                ("value", p.value.as_str().into()),
                            ])
                        })
                        .collect();
                    set_list(extra, key, items, &[]);
                }
            });
        }
    } else {
        for (bru, yaml) in auth_keys(&new.auth_mode) {
            if !changed(bru) {
                continue;
            }
            let written = value(bru).map(|v| match *bru {
                "private_key" => {
                    let (kind, value) =
                        match v.strip_prefix("@file(").and_then(|v| v.strip_suffix(')')) {
                            Some(path) => ("file", path),
                            None => ("text", v),
                        };
                    super::pairs([("type", kind.into()), ("value", value.into())])
                }
                "placement" if new.auth_mode == "apikey" && v == "queryparams" => "query".into(),
                "include_body_hash" | "maxBodySize" => scalar(v),
                _ => Value::from(v),
            });
            set(&mut auth, yaml, written, &[]);
        }
    }
    set(holder, "auth", Some(Value::Mapping(auth)), order);
}

fn variables(holder: &mut Mapping, old: &Model, new: &Model, order: &[&str]) {
    if old.vars != new.vars {
        rows(holder, "variables", &new.vars, order);
    }
    if old.response_vars != new.response_vars {
        actions(holder, &new.response_vars, order);
    }
}

fn actions(holder: &mut Mapping, vars: &[KeyValue], order: &[&str]) {
    let modeled = |v: &Value| {
        v.get("type").and_then(Value::as_str) == Some("set-variable")
            && v.get("phase").and_then(Value::as_str) == Some("after-response")
    };
    let (known, other): (Vec<Value>, Vec<Value>) =
        list(holder, "actions").into_iter().partition(modeled);
    let split = |name: &str| match name.strip_prefix('@') {
        Some(local) => (local.to_string(), "request"),
        None => (name.to_string(), "runtime"),
    };
    const ACTION: &[&str] = &["type", "phase", "selector", "variable", "disabled"];
    let mut items = merge(
        &known,
        vars,
        |item, pair| {
            item.get("variable")
                .and_then(Value::as_mapping)
                .is_some_and(|v| named(v, "name", &split(&pair.name).0))
        },
        |item, pair| {
            let (name, scope) = split(&pair.name);
            set(item, "type", Some("set-variable".into()), ACTION);
            set(item, "phase", Some("after-response".into()), ACTION);
            within(item, "selector", ACTION, |selector| {
                set(
                    selector,
                    "expression",
                    Some(pair.value.as_str().into()),
                    &[],
                );
                if !selector.contains_key("method") {
                    set(selector, "method", Some("jsonq".into()), &[]);
                }
            });
            within(item, "variable", ACTION, |variable| {
                set(variable, "name", Some(name.into()), &[]);
                set(variable, "scope", Some(scope.into()), &[]);
            });
            disabled(item, pair.enabled, ACTION);
        },
    );
    items.extend(other);
    set_list(holder, "actions", items, order);
}

fn assertions(runtime: &mut Mapping, new: &[KeyValue]) {
    const ASSERTION: &[&str] = &["expression", "operator", "value", "disabled"];
    let items = merge(
        &list(runtime, "assertions"),
        new,
        |item, pair| named(item, "expression", &pair.name),
        |item, pair| {
            set(
                item,
                "expression",
                Some(pair.name.as_str().into()),
                ASSERTION,
            );
            let (operator, value) = pair
                .value
                .split_once(' ')
                .unwrap_or((pair.value.as_str(), ""));
            set(item, "operator", Some(operator.into()), ASSERTION);
            set(item, "value", text(value), ASSERTION);
            disabled(item, pair.enabled, ASSERTION);
        },
    );
    set_list(runtime, "assertions", items, RUNTIME);
}

fn scripts(holder: &mut Mapping, old: &Model, new: &Model, order: &[&str]) {
    let changes = [
        ("before-request", &old.pre, &new.pre),
        ("after-response", &old.post, &new.post),
        ("tests", &old.tests, &new.tests),
    ];
    if changes.iter().all(|(_, old, new)| old == new) {
        return;
    }
    let mut items = list(holder, "scripts");
    for (kind, old, new) in changes {
        if old == new {
            continue;
        }
        let at = items
            .iter()
            .position(|s| s.get("type").and_then(Value::as_str) == Some(kind));
        match at {
            Some(at) if new.is_empty() => {
                items.remove(at);
            }
            Some(at) => {
                if let Value::Mapping(script) = &mut items[at] {
                    set(script, "code", Some(new.as_str().into()), &["type", "code"]);
                }
            }
            None if new.is_empty() => {}
            None => items.push(super::pairs([
                ("type", kind.into()),
                ("code", new.as_str().into()),
            ])),
        }
    }
    set_list(holder, "scripts", items, order);
}

fn docs(root: &mut Mapping, new: &str, rich: bool) {
    let value = text(new).map(|content| match root.get("docs") {
        Some(Value::Mapping(old)) => {
            let mut docs = old.clone();
            docs.insert("content".into(), content);
            Value::Mapping(docs)
        }
        Some(_) => content,
        // Bruno marks the docs of folders and collections as Markdown.
        None if rich => super::pairs([("content", content), ("type", "text/markdown".into())]),
        None => content,
    });
    set(root, "docs", value, TOP);
}
