//! The parts of a [`Document`] that a YAML file stores. Comparing two of
//! these tells what was edited, and whether a written file reads back right.

use std::collections::BTreeMap;

use brusso_bru::{Content, Document, Item, KeyValue, MultipartField};

use super::{Kind, OAUTH2_PARAMS, PLACEMENTS, SETTINGS};
use crate::protocols::{self, Message};

#[derive(Debug, Default, PartialEq)]
pub(super) struct Model {
    pub name: Option<String>,
    /// `http`, `graphql`, `grpc` or `websocket`; empty outside requests.
    pub protocol: String,
    pub seq: Option<String>,
    pub tags: Vec<String>,
    pub method: String,
    pub url: String,
    pub headers: Vec<KeyValue>,
    pub query: Vec<KeyValue>,
    pub path: Vec<KeyValue>,
    pub body_mode: String,
    pub body: Body,
    pub auth_mode: String,
    /// Non-empty authentication fields, by their `.bru` key.
    pub auth: BTreeMap<String, String>,
    pub auth_params: Vec<Param>,
    pub vars: Vec<KeyValue>,
    /// Response variables; a leading `@` makes one request-local.
    pub response_vars: Vec<KeyValue>,
    pub assertions: Vec<KeyValue>,
    pub pre: String,
    pub post: String,
    pub tests: String,
    pub settings: BTreeMap<String, String>,
    pub docs: String,
    pub app_code: String,
    pub app_enabled: bool,
    pub external: Option<crate::secrets::External>,
    pub color: Option<String>,
    pub extends: Option<String>,
    pub variables: Vec<KeyValue>,
    pub secrets: Vec<KeyValue>,
    pub messages: Vec<Message>,
    /// gRPC: `methodType` and the path of the `.proto` file.
    pub method_type: String,
    pub proto: String,
}

#[derive(Debug, Default, PartialEq)]
pub(super) enum Body {
    #[default]
    None,
    Text(String),
    Form(Vec<KeyValue>),
    Parts(Vec<MultipartField>),
    Files(Vec<MultipartField>),
    Graphql {
        query: String,
        variables: String,
    },
}

/// An OAuth 2 additional parameter.
#[derive(Debug, PartialEq)]
pub(super) struct Param {
    /// The YAML list it is in.
    pub list: &'static str,
    /// `header`, `query` or `body`.
    pub placement: &'static str,
    pub name: String,
    pub value: String,
}

impl Model {
    pub fn of(doc: &Document, kind: Kind) -> Self {
        let mut model = Model::default();
        let text = |block: &str| doc.text_block(block).unwrap_or_default().to_string();
        let value = |block: &str, key: &str| doc.get(block, key).map(str::to_string);
        model.name = value("meta", "name");
        model.seq = value("meta", "seq");
        match kind {
            Kind::Environment => {
                let environment = brusso_bru::Environment::from(doc);
                model.variables = environment.variables;
                model.external = crate::secrets::External::of(doc);
                model.secrets = environment.secrets;
                for node in &doc.nodes {
                    if let Item::Directive { key, value } = &node.item {
                        match key.as_str() {
                            "color" => model.color = Some(value.clone()),
                            "extends" => model.extends = Some(value.clone()),
                            _ => {}
                        }
                    }
                }
                return model;
            }
            Kind::Request => {
                model.body_mode = doc.body_mode().to_string();
                model.protocol = match doc.get("meta", "type") {
                    Some("grpc") => "grpc",
                    Some("websocket" | "ws") => "websocket",
                    _ if model.body_mode == "graphql" => "graphql",
                    _ => "http",
                }
                .to_string();
                model.tags = tags(doc);
                if model.protocol == "websocket" {
                    model.url = protocols::url(doc).to_string();
                    model.body_mode = String::new();
                    model.headers = doc.headers();
                    model.auth_mode = doc.get("ws", "auth").unwrap_or("none").to_string();
                    model.messages = protocols::messages(doc);
                } else if model.protocol == "grpc" {
                    let get = |key: &str| value("grpc", key).unwrap_or_default();
                    model.url = get("url");
                    model.method = get("method");
                    model.method_type = get("methodType");
                    model.proto = get("protoPath");
                    model.body_mode = String::new();
                    model.headers = doc.key_values("metadata");
                    model.auth_mode = doc.get("grpc", "auth").unwrap_or("none").to_string();
                    model.messages = protocols::messages(doc);
                } else {
                    model.method = doc.method().unwrap_or_else(|| "GET".to_string());
                    model.url = doc.url().unwrap_or_default().to_string();
                    model.headers = doc.headers();
                    model.query = doc.query_params();
                    model.path = doc.path_params();
                    model.body = body(doc, &model.body_mode);
                    model.auth_mode = doc.auth_mode().to_string();
                }
                model.app_code = doc.get("app", "code").unwrap_or_default().to_string();
                model.app_enabled = doc.get("app", "enabled") == Some("true");
                if doc.get("meta", "type") == Some("app") {
                    // An App is its code and nothing of a request.
                    return Model {
                        name: model.name,
                        seq: model.seq,
                        tags: model.tags,
                        protocol: "app".to_string(),
                        app_code: model.app_code,
                        ..Model::default()
                    };
                }
                model.assertions = doc.assertions();
                model.settings = SETTINGS
                    .into_iter()
                    .filter_map(|key| {
                        let value = doc.get("settings", key).filter(|v| !v.is_empty())?;
                        Some((key.to_string(), value.to_string()))
                    })
                    .collect();
            }
            Kind::Folder | Kind::Collection => {
                if kind == Kind::Collection {
                    model.name = None;
                    model.seq = None;
                }
                model.headers = doc.headers();
                model.auth_mode = doc.get("auth", "mode").unwrap_or("none").to_string();
            }
        }
        if !model.auth_mode.is_empty() {
            let block = format!("auth:{}", model.auth_mode);
            model.auth = doc
                .key_values(&block)
                .into_iter()
                .filter(|pair| pair.enabled && !pair.value.is_empty())
                .map(|pair| (pair.name, pair.value))
                .collect();
        }
        if model.auth_mode == "oauth2" {
            for (part, list) in OAUTH2_PARAMS {
                for (place, placement) in PLACEMENTS {
                    let block = format!("auth:oauth2:additional_params:{part}:{place}");
                    for pair in doc.key_values(&block) {
                        if pair.enabled {
                            model.auth_params.push(Param {
                                list,
                                placement,
                                name: pair.name,
                                value: pair.value,
                            });
                        }
                    }
                }
            }
        }
        model.vars = doc.request_vars();
        model.response_vars = doc.key_values("vars:post-response");
        model.pre = text("script:pre-request");
        model.post = text("script:post-response");
        model.tests = text("tests");
        model.docs = text("docs");
        model
    }
}

fn tags(doc: &Document) -> Vec<String> {
    for node in &doc.nodes {
        let Item::Block(block) = &node.item else {
            continue;
        };
        if block.name != "meta" {
            continue;
        }
        if let Content::Dict(entries) = &block.content {
            for entry in entries {
                if entry.key == "tags" {
                    if let brusso_bru::Value::List(tags) = &entry.value {
                        return tags.clone();
                    }
                }
            }
        }
    }
    Vec::new()
}

fn body(doc: &Document, mode: &str) -> Body {
    match mode {
        "json" | "text" | "xml" | "sparql" => {
            Body::Text(doc.body(mode).unwrap_or_default().to_string())
        }
        "formUrlEncoded" => Body::Form(doc.key_values("body:form-urlencoded")),
        "multipartForm" => Body::Parts(doc.multipart_fields()),
        "file" => Body::Files(
            doc.entries("body:file")
                .iter()
                .map(MultipartField::from)
                .collect(),
        ),
        "graphql" => Body::Graphql {
            query: doc
                .text_block("body:graphql")
                .unwrap_or_default()
                .to_string(),
            variables: doc
                .text_block("body:graphql:vars")
                .unwrap_or_default()
                .to_string(),
        },
        _ => Body::None,
    }
}
