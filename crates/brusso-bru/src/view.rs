//! Typed, read-only access to the parts of a document a client needs.

use crate::ast::{Block, Content, Document, Entry, Item};

const METHOD_BLOCKS: &[&str] = &[
    "get", "post", "put", "delete", "patch", "head", "options", "trace", "connect", "http",
];

/// A named value from a dictionary block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyValue {
    pub name: String,
    pub value: String,
    pub enabled: bool,
}

impl From<&Entry> for KeyValue {
    fn from(entry: &Entry) -> Self {
        KeyValue {
            name: entry.key.clone(),
            value: entry.text().to_string(),
            enabled: entry.enabled,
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

    fn key_values(&self, block: &str) -> Vec<KeyValue> {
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

    pub fn url(&self) -> Option<&str> {
        self.method_field("url")
    }

    /// The selected body mode (`json`, `text`, `none`, ...).
    pub fn body_mode(&self) -> &str {
        self.method_field("body").unwrap_or("none")
    }

    /// The selected auth mode (`bearer`, `inherit`, `none`, ...).
    pub fn auth_mode(&self) -> &str {
        self.method_field("auth").unwrap_or("none")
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

    /// Request variables. The `@` marking a local variable is removed.
    pub fn request_vars(&self) -> Vec<KeyValue> {
        let mut vars = self.key_values("vars:pre-request");
        for var in &mut vars {
            if let Some(name) = var.name.strip_prefix('@') {
                var.name = name.to_string();
            }
        }
        vars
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
