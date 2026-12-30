//! Responses kept in the request file, as Bruno's "examples": `example`
//! blocks in `.bru`, the `examples` list in YAML.

use std::path::Path;

use brusso_bru::{Block, Content, Item, Node};
use serde_yaml_ng::{Mapping, Value};

use crate::{format::Format, save, yml};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Example {
    pub name: String,
    pub method: String,
    pub url: String,
    pub status: u16,
    pub status_text: String,
    pub headers: Vec<(String, String)>,
    /// `json`, `xml`, `html` or `text`.
    pub body_type: String,
    pub body: String,
}

impl Example {
    /// The type Bruno names for a response of `content_type`.
    pub fn body_type_of(content_type: &str) -> &'static str {
        let kind = content_type.to_ascii_lowercase();
        if kind.contains("json") {
            "json"
        } else if kind.contains("html") {
            "html"
        } else if kind.contains("xml") {
            "xml"
        } else {
            "text"
        }
    }

    /// Headers that must not be written into a file people share.
    fn shared_headers(&self) -> impl Iterator<Item = &(String, String)> {
        self.headers.iter().filter(|(name, value)| {
            !name.eq_ignore_ascii_case("set-cookie") && !value.contains(['\n', '\r'])
        })
    }
}

fn read_file(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| e.to_string())
}

/// The examples of the request in `path`, in file order.
pub fn list(path: &Path) -> Result<Vec<Example>, String> {
    let source = read_file(path)?;
    match Format::of_file(path) {
        Format::Bru => {
            let doc = brusso_bru::parse(&source).map_err(|e| e.to_string())?;
            Ok(doc
                .nodes
                .iter()
                .filter_map(|node| match &node.item {
                    Item::Block(Block {
                        name,
                        content: Content::Text(text),
                    }) if name == "example" => Some(from_bru(text)),
                    _ => None,
                })
                .collect())
        }
        Format::Yml => {
            let root: Mapping = serde_yaml_ng::from_str(&source).map_err(|e| e.to_string())?;
            Ok(root
                .get("examples")
                .and_then(Value::as_sequence)
                .map(|items| items.iter().map(from_yml).collect())
                .unwrap_or_default())
        }
    }
}

/// Appends `example` to the request in `path`.
pub fn add(path: &Path, example: &Example) -> Result<(), String> {
    let source = read_file(path)?;
    let text = match Format::of_file(path) {
        Format::Bru => {
            let mut doc = brusso_bru::parse(&source).map_err(|e| e.to_string())?;
            doc.nodes.push(Node {
                blank_lines_before: 1,
                item: Item::Block(Block {
                    name: "example".to_string(),
                    content: Content::Text(to_bru(example)?),
                }),
            });
            doc.to_bru().map_err(|e| e.to_string())?
        }
        Format::Yml => {
            let mut root: Mapping = serde_yaml_ng::from_str(&source).map_err(|e| e.to_string())?;
            let mut items = root
                .get("examples")
                .and_then(Value::as_sequence)
                .cloned()
                .unwrap_or_default();
            items.push(to_yml(example));
            yml::set_examples(&mut root, items)?
        }
    };
    write(path, &source, text)
}

/// Removes the example at `index`, counted as [`list`] does.
pub fn remove(path: &Path, index: usize) -> Result<(), String> {
    let source = read_file(path)?;
    let gone = || "That example is no longer in the file.".to_string();
    let text = match Format::of_file(path) {
        Format::Bru => {
            let mut doc = brusso_bru::parse(&source).map_err(|e| e.to_string())?;
            let at = doc
                .nodes
                .iter()
                .enumerate()
                .filter(
                    |(_, node)| matches!(&node.item, Item::Block(block) if block.name == "example"),
                )
                .map(|(at, _)| at)
                .nth(index)
                .ok_or_else(gone)?;
            doc.nodes.remove(at);
            doc.to_bru().map_err(|e| e.to_string())?
        }
        Format::Yml => {
            let mut root: Mapping = serde_yaml_ng::from_str(&source).map_err(|e| e.to_string())?;
            let mut items = root
                .get("examples")
                .and_then(Value::as_sequence)
                .cloned()
                .unwrap_or_default();
            if index >= items.len() {
                return Err(gone());
            }
            items.remove(index);
            yml::set_examples(&mut root, items)?
        }
    };
    write(path, &source, text)
}

/// Replaces the file, keeping its line endings.
fn write(path: &Path, source: &str, mut text: String) -> Result<(), String> {
    if source.contains("\r\n") && !text.contains("\r\n") {
        text = text.replace('\n', "\r\n");
    }
    save::replace(path, source, &text).map_err(|e| e.to_string())
}

/// One line, so that it cannot end a block early.
fn line(text: &str) -> String {
    text.replace(['\n', '\r'], " ")
}

fn indented(text: &str, spaces: usize) -> String {
    let pad = " ".repeat(spaces);
    text.lines()
        .map(|l| format!("{pad}{l}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The inside of an `example` block, laid out as Bruno writes it.
fn to_bru(example: &Example) -> Result<String, String> {
    if example.body.contains("'''") {
        return Err("A body containing ''' cannot be written into a .bru file.".to_string());
    }
    let mut out = format!(
        "name: {}\n\nrequest: {{\n  url: {}\n  method: {}\n  mode: none\n}}\n\nresponse: {{\n",
        line(&example.name),
        line(&example.url),
        example.method.to_ascii_lowercase(),
    );
    let headers: Vec<String> = example
        .shared_headers()
        .map(|(name, value)| {
            let name = if name.contains([':', '"', '{', '}', ' ']) {
                format!("\"{}\"", name.replace('"', "\\\""))
            } else {
                name.clone()
            };
            format!("    {name}: {value}")
        })
        .collect();
    if !headers.is_empty() {
        out.push_str(&format!("  headers: {{\n{}\n  }}\n\n", headers.join("\n")));
    }
    out.push_str(&format!("  status: {{\n    code: {}\n", example.status));
    if !example.status_text.is_empty() {
        out.push_str(&format!("    text: {}\n", line(&example.status_text)));
    }
    out.push_str(&format!(
        "  }}\n\n  body: {{\n    type: {}\n    content: '''\n{}\n    '''\n  }}\n}}",
        example.body_type,
        indented(&example.body, 6)
    ));
    Ok(out)
}

/// Reads what [`to_bru`] and Bruno write.
fn from_bru(text: &str) -> Example {
    let mut example = Example::default();
    // The names of the `{` blocks around the current line.
    let mut open: Vec<String> = Vec::new();
    let mut lines = text.lines();
    while let Some(raw) = lines.next() {
        let trimmed = raw.trim();
        if trimmed == "}" {
            open.pop();
            continue;
        }
        let Some((key, value)) = split(trimmed) else {
            continue;
        };
        let value = value.trim();
        if value == "{" {
            open.push(key);
            continue;
        }
        let path: Vec<&str> = open.iter().map(String::as_str).collect();
        if value == "'''" {
            let indent = raw.len() - raw.trim_start().len() + 2;
            let mut body = Vec::new();
            for raw in lines.by_ref() {
                if raw.trim_start().starts_with("'''") {
                    break;
                }
                let spaces = raw.len() - raw.trim_start_matches(' ').len();
                body.push(&raw[spaces.min(indent)..]);
            }
            if path == ["response", "body"] && key == "content" {
                example.body = body.join("\n");
            }
            continue;
        }
        match (path.as_slice(), key.as_str()) {
            ([], "name") => example.name = value.to_string(),
            (["request"], "url") => example.url = value.to_string(),
            (["request"], "method") => example.method = value.to_ascii_uppercase(),
            (["response", "status"], "code") => example.status = value.parse().unwrap_or(0),
            (["response", "status"], "text") => example.status_text = value.to_string(),
            (["response", "body"], "type") => example.body_type = value.to_string(),
            (["response", "headers"], _) => example.headers.push((key, value.to_string())),
            _ => {}
        }
    }
    example
}

/// `key: value`, where the key may be quoted and hold colons (`body:json`).
fn split(line: &str) -> Option<(String, &str)> {
    if let Some(rest) = line.strip_prefix('"') {
        let mut key = String::new();
        let mut chars = rest.char_indices();
        while let Some((at, c)) = chars.next() {
            match c {
                '\\' => key.extend(chars.next().map(|(_, c)| c)),
                '"' => return Some((key, rest[at + 1..].strip_prefix(':')?)),
                _ => key.push(c),
            }
        }
        return None;
    }
    // `name: value`, or a block such as `body:json: {`.
    let at = line
        .find(": ")
        .or_else(|| line.strip_suffix(':').map(str::len))?;
    Some((line[..at].to_string(), &line[at + 1..]))
}

fn string(map: &Mapping, key: &str) -> String {
    map.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn from_yml(item: &Value) -> Example {
    let empty = Mapping::new();
    let part = |map: &'_ Mapping, key: &str| -> Mapping {
        map.get(key)
            .and_then(Value::as_mapping)
            .cloned()
            .unwrap_or_default()
    };
    let item = item.as_mapping().unwrap_or(&empty);
    let (request, response) = (part(item, "request"), part(item, "response"));
    let body = part(&response, "body");
    Example {
        name: string(item, "name"),
        method: string(&request, "method"),
        url: string(&request, "url"),
        status: response
            .get("status")
            .and_then(Value::as_u64)
            .and_then(|n| u16::try_from(n).ok())
            .unwrap_or(0),
        status_text: string(&response, "statusText"),
        headers: response
            .get("headers")
            .and_then(Value::as_sequence)
            .map(|rows| {
                rows.iter()
                    .filter_map(Value::as_mapping)
                    .map(|row| (string(row, "name"), string(row, "value")))
                    .collect()
            })
            .unwrap_or_default(),
        body_type: string(&body, "type"),
        body: string(&body, "data"),
    }
}

fn mapping<const N: usize>(pairs: [(&str, Value); N]) -> Mapping {
    pairs
        .into_iter()
        .map(|(key, value)| (Value::from(key), value))
        .collect()
}

fn to_yml(example: &Example) -> Value {
    let request = mapping([
        ("url", Value::from(example.url.as_str())),
        ("method", Value::from(example.method.to_ascii_uppercase())),
    ]);
    let mut response = mapping([("status", Value::from(example.status))]);
    if !example.status_text.is_empty() {
        response.insert("statusText".into(), example.status_text.as_str().into());
    }
    let headers: Vec<Value> = example
        .shared_headers()
        .map(|(name, value)| {
            Value::Mapping(mapping([
                ("name", name.as_str().into()),
                ("value", value.as_str().into()),
            ]))
        })
        .collect();
    if !headers.is_empty() {
        response.insert("headers".into(), headers.into());
    }
    response.insert(
        "body".into(),
        Value::Mapping(mapping([
            ("type", example.body_type.as_str().into()),
            ("data", example.body.as_str().into()),
        ])),
    );
    Value::Mapping(mapping([
        ("name", Value::from(example.name.as_str())),
        ("request", Value::Mapping(request)),
        ("response", Value::Mapping(response)),
    ]))
}
