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

    /// The text of the `@description(...)` annotation, as Bruno reads it.
    /// Empty when there is none.
    pub fn description(&self) -> String {
        let Some(args) = self
            .annotations
            .iter()
            .find_map(|a| a.strip_prefix("@description(")?.strip_suffix(')'))
        else {
            return String::new();
        };
        if let Some(block) = args.strip_prefix("'''").and_then(|a| a.strip_suffix("'''")) {
            let lines: Vec<&str> = block.trim_matches('\n').lines().collect();
            let indent = lines
                .iter()
                .filter(|l| !l.trim().is_empty())
                .map(|l| l.len() - l.trim_start_matches(' ').len())
                .min()
                .unwrap_or(0);
            return lines
                .iter()
                .map(|l| l.get(indent..).unwrap_or_default())
                .collect::<Vec<_>>()
                .join("\n")
                .replace("\\'\\'\\'", "'''");
        }
        if let Some(text) = args.strip_prefix('"').and_then(|a| a.strip_suffix('"')) {
            let mut out = String::new();
            let mut chars = text.chars();
            while let Some(c) = chars.next() {
                if c != '\\' {
                    out.push(c);
                    continue;
                }
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some(other) => out.push(other),
                    None => out.push('\\'),
                }
            }
            return out;
        }
        args.strip_prefix('\'')
            .and_then(|a| a.strip_suffix('\''))
            .unwrap_or(args)
            .to_string()
    }

    /// Writes `text` as the description, or takes the annotation away when it
    /// is empty. Other annotations stay.
    pub fn set_description(&mut self, text: &str) {
        if self.description() == text {
            return;
        }
        let at = self
            .annotations
            .iter()
            .position(|a| a.starts_with("@description("));
        if let Some(at) = at {
            self.annotations.remove(at);
        }
        if text.is_empty() {
            return;
        }
        let annotation = if text.contains('\n') {
            let inner: Vec<String> = text
                .replace("'''", "\\'\\'\\'")
                .lines()
                .map(|l| format!("  {l}"))
                .collect();
            format!("@description('''\n{}\n''')", inner.join("\n"))
        } else if text.contains('\'') {
            let quoted = text.replace('\\', "\\\\").replace('"', "\\\"");
            format!("@description(\"{quoted}\")")
        } else {
            format!("@description('{text}')")
        };
        self.annotations.insert(at.unwrap_or(0), annotation);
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
