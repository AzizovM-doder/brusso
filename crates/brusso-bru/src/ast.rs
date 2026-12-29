/// A whole `.bru` file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Document {
    pub nodes: Vec<Node>,
    /// The file used `\r\n` line endings; they are restored on save.
    pub crlf: bool,
}

/// A top-level item together with the spacing before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub blank_lines_before: usize,
    pub item: Item,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Block(Block),
    /// A one-line `key: value` statement, used by environment files
    /// (`color:` and `extends:`).
    Directive {
        key: String,
        value: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub name: String,
    pub content: Content,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// `key: value` pairs, e.g. `headers { ... }`.
    Dict(Vec<Entry>),
    /// Free text with the two-space block indentation removed, e.g.
    /// `body:json { ... }`.
    Text(String),
    /// `name [ a, b ]`, e.g. `vars:secret`.
    List(Vec<ListItem>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Decorator lines such as `@description('...')`, written above the pair.
    pub annotations: Vec<String>,
    pub key: String,
    /// `false` for entries prefixed with `~`.
    pub enabled: bool,
    /// The key was written as `"key"`.
    pub quoted: bool,
    pub value: Value,
    /// `@contentType(...)` found after the closing `'''` of a multiline value.
    pub trailing: Option<String>,
}

impl Entry {
    /// An enabled, unannotated text entry.
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Entry {
            annotations: Vec::new(),
            key: key.into(),
            enabled: true,
            quoted: false,
            value: Value::Text(value.into()),
            trailing: None,
        }
    }

    /// The value without surrounding whitespace, as Bruno reads it.
    /// Lists (`tags`) yield an empty string.
    pub fn text(&self) -> &str {
        match &self.value {
            Value::Text(text) => text.trim(),
            Value::List(_) => "",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// Single-line, or multiline (`'''`) when it contains a newline.
    Text(String),
    /// A bracketed list inside a dictionary, e.g. `tags: [ ... ]`.
    List(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListItem {
    pub annotations: Vec<String>,
    pub name: String,
    pub enabled: bool,
}
