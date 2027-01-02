//! Typed, read-only access to the parts of a document a client needs.

use crate::ast::{Block, Content, Document, Entry, Item, Value};

const METHOD_BLOCKS: &[&str] = &[
    "get", "post", "put", "delete", "patch", "head", "options", "trace", "connect", "http",
];

/// A named value from a dictionary block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyValue {
    pub name: String,
    pub value: String,
    pub enabled: bool,
    /// The `@description(...)` line above the pair; empty when there is none.
    pub description: String,
}

impl From<&Entry> for KeyValue {
    fn from(entry: &Entry) -> Self {
        KeyValue {
            name: entry.key.clone(),
            value: entry.text().to_string(),
            enabled: entry.enabled,
            description: entry.description(),
        }
    }
}

impl Document {
    /// The first block called `name`.
    pub fn block(&self, name: &str) -> Option<&Block> {
        self.nodes.iter().find_map(|node| match &node.item {
            Item::Block(block) if block.name == name => Some(block),
            _ => None,
        })
    }

    /// The entries of a dictionary block; empty when there is none.
    pub fn entries(&self, block: &str) -> &[Entry] {
        match self.block(block).map(|b| &b.content) {
            Some(Content::Dict(entries)) => entries,
            _ => &[],
        }
    }

    /// The pairs of a dictionary block, disabled ones included.
    pub fn key_values(&self, block: &str) -> Vec<KeyValue> {
        self.entries(block).iter().map(KeyValue::from).collect()
    }

    /// The value of the first enabled `key` in a dictionary block.
    pub fn get(&self, block: &str, key: &str) -> Option<&str> {
        self.entries(block)
            .iter()
            .find(|e| e.enabled && e.key == key)
            .map(Entry::text)
    }

    /// The content of a text block.
    pub fn text_block(&self, name: &str) -> Option<&str> {
        match self.block(name).map(|b| &b.content) {
            Some(Content::Text(text)) => Some(text),
            _ => None,
        }
    }

    fn method_block(&self) -> Option<&str> {
        self.nodes.iter().find_map(|node| match &node.item {
            Item::Block(block) if METHOD_BLOCKS.contains(&block.name.as_str()) => {
                Some(block.name.as_str())
            }
            _ => None,
        })
    }

    fn method_field(&self, key: &str) -> Option<&str> {
        self.get(self.method_block()?, key)
    }

    /// `meta.name`, the label shown in the sidebar.
    pub fn name(&self) -> Option<&str> {
        self.get("meta", "name")
    }

    /// The upper-cased HTTP method, or `None` if this is not an HTTP request.
    pub fn method(&self) -> Option<String> {
        match self.method_block()? {
            // `http { method: PURGE }` holds non-standard methods.
            "http" => self.method_field("method").map(str::to_uppercase),
            block => Some(block.to_uppercase()),
        }
    }

    /// `meta.tags`.
    pub fn tags(&self) -> Vec<String> {
        self.entries("meta")
            .iter()
            .filter(|e| e.enabled && e.key == "tags")
            .flat_map(|e| match &e.value {
                crate::Value::List(tags) => tags.clone(),
                _ => Vec::new(),
            })
            .collect()
    }

    pub fn url(&self) -> Option<&str> {
        self.method_field("url")
    }

    /// The selected body mode (`json`, `text`, `none`, ...).
    pub fn body_mode(&self) -> &str {
        self.method_field("body").unwrap_or("none")
    }

    /// The selected auth mode (`bearer`, `inherit`, `none`, ...).
    pub fn auth_mode(&self) -> &str {
        // A WebSocket or gRPC request keeps it beside its address.
        self.method_field("auth")
            .or_else(|| self.get("ws", "auth"))
            .or_else(|| self.get("grpc", "auth"))
            .unwrap_or("none")
    }

    /// The `body:json`, `body:text` or `body:xml` text for `mode`.
    pub fn body(&self, mode: &str) -> Option<&str> {
        self.text_block(&format!("body:{mode}")).or_else(|| {
            // Older files write the JSON body as a bare `body` block.
            (mode == "json").then(|| self.text_block("body")).flatten()
        })
    }

    pub fn headers(&self) -> Vec<KeyValue> {
        self.key_values("headers")
    }

    /// The fields of `body:multipart-form`, disabled ones included.
    pub fn multipart_fields(&self) -> Vec<MultipartField> {
        self.entries("body:multipart-form")
            .iter()
            .map(MultipartField::from)
            .collect()
    }

    /// `params:query`, or the older `query` block.
    pub fn query_params(&self) -> Vec<KeyValue> {
        let params = self.key_values("params:query");
        if params.is_empty() {
            self.key_values("query")
        } else {
            params
        }
    }

    pub fn path_params(&self) -> Vec<KeyValue> {
        self.key_values("params:path")
    }

    /// `vars:post-response`: variable name to JavaScript expression.
    pub fn response_vars(&self) -> Vec<KeyValue> {
        self.local_names("vars:post-response")
    }

    /// The `assert` block: expression to `operator value`.
    pub fn assertions(&self) -> Vec<KeyValue> {
        self.key_values("assert")
    }

    pub fn pre_request_script(&self) -> &str {
        self.text_block("script:pre-request").unwrap_or_default()
    }

    pub fn post_response_script(&self) -> &str {
        self.text_block("script:post-response").unwrap_or_default()
    }

    pub fn tests(&self) -> &str {
        self.text_block("tests").unwrap_or_default()
    }

    pub fn docs(&self) -> &str {
        self.text_block("docs").unwrap_or_default()
    }

    /// The selected file of `body:file` and its `@contentType`.
    pub fn body_file(&self) -> Option<(String, Option<String>)> {
        let entry = self.entries("body:file").iter().find(|e| e.enabled)?;
        let field = MultipartField::from(entry);
        let path = match field.value {
            PartValue::Files(paths) => paths.into_iter().next()?,
            PartValue::Text(text) => text,
        };
        Some((path, field.content_type))
    }

    /// The `settings` block, which tunes how one request is sent.
    pub fn settings(&self) -> Settings {
        let get = |key: &str| self.get("settings", key).filter(|v| !v.is_empty());
        let flag = |key: &str| get(key).map(|v| v == "true");
        Settings {
            encode_url: flag("encodeUrl").unwrap_or(false),
            timeout_ms: get("timeout").and_then(|v| v.parse().ok()),
            follow_redirects: flag("followRedirects"),
            max_redirects: get("maxRedirects").and_then(|v| v.parse().ok()),
            forward_authorization: flag("forwardAuthorizationHeader"),
        }
    }

    /// Request variables. The `@` marking a local variable is removed.
    pub fn request_vars(&self) -> Vec<KeyValue> {
        self.local_names("vars:pre-request")
    }

    fn local_names(&self, block: &str) -> Vec<KeyValue> {
        let mut vars = self.key_values(block);
        for var in &mut vars {
            if let Some(name) = var.name.strip_prefix('@') {
                var.name = name.to_string();
            }
        }
        vars
    }
}

/// The `settings` block. `None` means the default applies.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Settings {
    pub encode_url: bool,
    /// `0` means no limit.
    pub timeout_ms: Option<u64>,
    pub follow_redirects: Option<bool>,
    pub max_redirects: Option<u32>,
    pub forward_authorization: Option<bool>,
}

/// What one `body:multipart-form` entry sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartValue {
    Text(String),
    /// `@file(a|b)`; every path is sent as a part of its own.
    Files(Vec<String>),
}

/// One entry of `body:multipart-form`, as Bruno reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MultipartField {
    pub name: String,
    pub value: PartValue,
    /// The `@contentType(...)` written after the value.
    pub content_type: Option<String>,
    pub enabled: bool,
}

const CONTENT_TYPE: &str = "@contentType(";

impl From<&Entry> for MultipartField {
    fn from(entry: &Entry) -> Self {
        let mut text = entry.text();
        // After a `'''` value the parser keeps the annotation apart.
        let mut content_type = entry
            .trailing
            .as_deref()
            .and_then(|t| t.trim().strip_prefix(CONTENT_TYPE)?.strip_suffix(')'));
        if content_type.is_none() {
            if let Some(inner) = text.strip_suffix(')') {
                if let Some(at) = inner.find(CONTENT_TYPE) {
                    content_type = Some(&inner[at + CONTENT_TYPE.len()..]);
                    text = inner[..at].trim_end();
                }
            }
        }
        let files = text
            .strip_prefix("@file(")
            .and_then(|rest| rest.strip_suffix(')'));
        MultipartField {
            name: entry.key.clone(),
            value: match files {
                Some(paths) => PartValue::Files(
                    paths
                        .split('|')
                        .filter(|p| !p.is_empty())
                        .map(str::to_string)
                        .collect(),
                ),
                None => PartValue::Text(text.to_string()),
            },
            content_type: content_type
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_string),
            enabled: entry.enabled,
        }
    }
}

impl MultipartField {
    /// The entry to write for this field. `original` is the entry it was read
    /// from: its annotations are kept, and so is its spelling when only
    /// `enabled` differs.
    pub fn to_entry(&self, original: Option<&Entry>) -> Entry {
        if let Some(original) = original {
            let was = MultipartField::from(original);
            if (&was.name, &was.value, &was.content_type)
                == (&self.name, &self.value, &self.content_type)
            {
                let mut entry = original.clone();
                entry.enabled = self.enabled;
                return entry;
            }
        }
        let mut value = match &self.value {
            PartValue::Text(text) => text.clone(),
            PartValue::Files(paths) => format!("@file({})", paths.join("|")),
        };
        let mut trailing = None;
        if let Some(content_type) = &self.content_type {
            let annotation = format!("{CONTENT_TYPE}{content_type})");
            if value.contains('\n') {
                trailing = Some(annotation);
            } else if value.is_empty() {
                value = annotation;
            } else {
                value = format!("{value} {annotation}");
            }
        }
        let mut entry = original
            .cloned()
            .unwrap_or_else(|| Entry::new(&self.name, ""));
        entry.key = self.name.clone();
        entry.value = Value::Text(value);
        entry.trailing = trailing;
        entry.enabled = self.enabled;
        entry
    }
}

/// The contents of an `environments/<name>.bru` file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Environment {
    pub variables: Vec<KeyValue>,
    /// Names of secret variables. Bruno does not store their values in the file.
    pub secrets: Vec<KeyValue>,
}

impl From<&Document> for Environment {
    fn from(doc: &Document) -> Self {
        let secrets = match doc.block("vars:secret").map(|b| &b.content) {
            Some(Content::List(items)) => items
                .iter()
                .map(|item| KeyValue {
                    name: item.name.clone(),
                    value: String::new(),
                    enabled: item.enabled,
                    description: String::new(),
                })
                .collect(),
            _ => Vec::new(),
        };
        Environment {
            variables: doc.key_values("vars"),
            secrets,
        }
    }
}
