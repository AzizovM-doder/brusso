//! In-memory edits to a parsed request.
//!
//! The [`Document`] stays the only copy of the request, so what is sent is
//! exactly what the screen shows. Writing it to disk is [`crate::save`].

use brusso_bru::{
    Block, Content, Document, Entry, Item, KeyValue, MultipartField, Node, PartValue, Value,
};

pub const METHODS: [&str; 7] = ["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"];
/// Body modes [`brusso_http::prepare`] can send.
pub const BODY_MODES: [&str; 9] = [
    "none",
    "json",
    "text",
    "xml",
    "sparql",
    "graphql",
    "formUrlEncoded",
    MULTIPART,
    "file",
];
/// Bruno's name for a `multipart/form-data` body.
pub const MULTIPART: &str = "multipartForm";
/// Auth modes [`brusso_http::prepare`] understands.
pub const AUTH_MODES: [&str; 12] = [
    "none",
    "inherit",
    "basic",
    "bearer",
    "apikey",
    "oauth2",
    "digest",
    "oauth1",
    "awsv4",
    "ntlm",
    "wsse",
    "akamai-edgegrid",
];

const METHOD_BLOCKS: [&str; 10] = [
    "get", "post", "put", "delete", "patch", "head", "options", "trace", "connect", "http",
];

fn block_index(doc: &Document, name: &str) -> Option<usize> {
    doc.nodes
        .iter()
        .position(|node| matches!(&node.item, Item::Block(b) if b.name == name))
}

fn method_index(doc: &Document) -> Option<usize> {
    doc.nodes.iter().position(
        |node| matches!(&node.item, Item::Block(b) if METHOD_BLOCKS.contains(&b.name.as_str())),
    )
}

fn method_block_name(doc: &Document) -> Option<String> {
    match &doc.nodes[method_index(doc)?].item {
        Item::Block(block) => Some(block.name.clone()),
        Item::Directive { .. } => None,
    }
}

fn push_block(doc: &mut Document, name: &str, content: Content) {
    doc.nodes.push(Node {
        blank_lines_before: usize::from(!doc.nodes.is_empty()),
        item: Item::Block(Block {
            name: name.to_string(),
            content,
        }),
    });
}

/// Removes `key` from a dictionary block, and the block once it is empty.
pub fn remove_field(doc: &mut Document, block: &str, key: &str) {
    let mut entries = doc.entries(block).to_vec();
    let before = entries.len();
    entries.retain(|e| e.key != key);
    if entries.len() != before {
        set_entries(doc, block, entries);
    }
}

/// Writes a text block such as `tests`; empty text removes it.
pub fn set_text(doc: &mut Document, name: &str, text: &str) {
    let text = &text.replace("\r\n", "\n");
    if doc.text_block(name).unwrap_or_default() == text {
        return;
    }
    match block_index(doc, name) {
        Some(index) if text.is_empty() => {
            doc.nodes.remove(index);
        }
        Some(index) => {
            if let Item::Block(block) = &mut doc.nodes[index].item {
                block.content = Content::Text(text.to_string());
            }
        }
        None => push_block(doc, name, Content::Text(text.to_string())),
    }
}

/// Sets the file of `body:file` and its content type.
pub fn set_body_file(doc: &mut Document, path: &str, content_type: &str) {
    let (old_path, old_type) = doc.body_file().unwrap_or_default();
    if old_path == path && old_type.as_deref().unwrap_or_default() == content_type {
        return;
    }
    let entries = if path.is_empty() {
        Vec::new()
    } else {
        let field = MultipartField {
            name: "file".to_string(),
            value: PartValue::Files(vec![path.to_string()]),
            content_type: (!content_type.is_empty()).then(|| content_type.to_string()),
            enabled: true,
        };
        vec![field.to_entry(None)]
    };
    set_entries(doc, "body:file", entries);
}

/// Sets `key` in a dictionary block, creating either as needed.
pub fn set_field(doc: &mut Document, block: &str, key: &str, value: &str) {
    if doc.get(block, key) == Some(value) {
        return;
    }
    if let Some(index) = block_index(doc, block) {
        if let Item::Block(found) = &mut doc.nodes[index].item {
            if let Content::Dict(entries) = &mut found.content {
                match entries.iter_mut().find(|e| e.enabled && e.key == key) {
                    Some(entry) => entry.value = Value::Text(value.to_string()),
                    None => entries.push(Entry::new(key, value)),
                }
                return;
            }
        }
    }
    push_block(doc, block, Content::Dict(vec![Entry::new(key, value)]));
}

/// `text` as a one-line input shows it: without line breaks and tabs.
fn shown(text: &str) -> String {
    text.replace(['\n', '\r', '\t'], "")
}

/// Replaces the pairs of a dictionary block, keeping the annotations of the
/// entries that survive. An empty list removes the block.
pub fn set_rows(doc: &mut Document, block: &str, rows: &[KeyValue]) {
    let mut old: Vec<Option<Entry>> = doc.entries(block).iter().cloned().map(Some).collect();
    let entries: Vec<Entry> = rows
        .iter()
        .enumerate()
        .map(|(i, row)| {
            let same = |e: &Option<Entry>| {
                e.as_ref()
                    .is_some_and(|e| e.key == row.name || shown(&e.key) == row.name)
            };
            let at = if old.get(i).is_some_and(same) {
                Some(i)
            } else {
                old.iter().position(same)
            };
            let mut entry = at
                .and_then(|at| old[at].take())
                .unwrap_or_else(|| Entry::new(&row.name, &row.value));
            // A multiline value looks different in its input; leave it alone
            // unless the user really typed something else.
            if entry.text() != row.value && shown(entry.text()) != row.value {
                entry.value = Value::Text(row.value.clone());
            }
            entry.enabled = row.enabled;
            entry.set_description(&row.description);
            entry
        })
        .collect();
    set_entries(doc, block, entries);
}

/// Puts `entries` into a dictionary block. An empty list removes the block.
fn set_entries(doc: &mut Document, block: &str, entries: Vec<Entry>) {
    match block_index(doc, block) {
        Some(index) if entries.is_empty() => {
            doc.nodes.remove(index);
        }
        Some(index) => {
            if let Item::Block(found) = &mut doc.nodes[index].item {
                found.content = Content::Dict(entries);
            }
        }
        None if entries.is_empty() => {}
        None => push_block(doc, block, Content::Dict(entries)),
    }
}

/// One row of the form-data table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MultipartRow {
    /// The entry the row was read from; `None` for a row added on screen.
    pub original: Option<Entry>,
    pub field: MultipartField,
}

pub fn multipart_rows(doc: &Document) -> Vec<MultipartRow> {
    doc.entries("body:multipart-form")
        .iter()
        .map(|entry| MultipartRow {
            original: Some(entry.clone()),
            field: entry.into(),
        })
        .collect()
}

/// Writes the form-data table. A row nothing was typed into is left out.
pub fn set_multipart(doc: &mut Document, rows: &[MultipartRow]) {
    let entries = rows
        .iter()
        .filter_map(|row| {
            let mut field = row.field.clone();
            // A one-line input cannot show line breaks; what still looks the
            // same was not edited.
            if let Some(original) = &row.original {
                let was = MultipartField::from(original);
                if shown(&was.name) == field.name {
                    field.name = was.name;
                }
                let unedited = match (&was.value, &field.value) {
                    (PartValue::Text(a), PartValue::Text(b)) => shown(a) == *b,
                    (PartValue::Files(a), PartValue::Files(b)) => {
                        a.iter().map(|p| shown(p)).eq(b.iter().cloned())
                    }
                    _ => false,
                };
                if unedited {
                    field.value = was.value;
                }
                if was.content_type.as_deref().map(shown) == field.content_type {
                    field.content_type = was.content_type;
                }
            }
            let empty = match &field.value {
                PartValue::Text(text) => text.is_empty(),
                PartValue::Files(paths) => paths.is_empty(),
            };
            let blank = row.original.is_none()
                && field.name.is_empty()
                && field.content_type.is_none()
                && empty;
            (!blank).then(|| field.to_entry(row.original.as_ref()))
        })
        .collect();
    set_entries(doc, "body:multipart-form", entries);
}

/// The dictionary block `key` of the method block, e.g. `url` or `auth`.
fn set_method_field(doc: &mut Document, key: &str, value: &str) {
    let block = method_block_name(doc).unwrap_or_else(|| "get".to_string());
    set_field(doc, &block, key, value);
}

pub fn set_method(doc: &mut Document, method: &str) {
    let lower = method.to_lowercase();
    let custom = !METHOD_BLOCKS.contains(&lower.as_str()) || lower == "http";
    let name = if custom { "http" } else { lower.as_str() };
    match method_index(doc) {
        Some(index) => {
            if let Item::Block(block) = &mut doc.nodes[index].item {
                block.name = name.to_string();
                if let Content::Dict(entries) = &mut block.content {
                    entries.retain(|e| e.key != "method");
                    if custom {
                        entries.insert(0, Entry::new("method", method));
                    }
                }
            }
        }
        None => {
            let entries = if custom {
                vec![Entry::new("method", method)]
            } else {
                Vec::new()
            };
            push_block(doc, name, Content::Dict(entries));
        }
    }
}

pub fn set_body_mode(doc: &mut Document, mode: &str) {
    set_method_field(doc, "body", mode);
}

pub fn set_auth_mode(doc: &mut Document, mode: &str) {
    match crate::protocols::block(doc) {
        Some(block) => set_field(doc, block, "auth", mode),
        None => set_method_field(doc, "auth", mode),
    }
}

/// Writes the text of `body:<mode>`.
pub fn set_body(doc: &mut Document, mode: &str, text: &str) {
    // Pasted Windows line endings; the file's own style is applied on save.
    let text = &text.replace("\r\n", "\n");
    if doc.body(mode).unwrap_or_default() == text {
        return;
    }
    let mut name = format!("body:{mode}");
    // Older files write the JSON body as a bare `body` block.
    if mode == "json" && block_index(doc, &name).is_none() && block_index(doc, "body").is_some() {
        name = "body".to_string();
    }
    match block_index(doc, &name) {
        Some(index) => {
            if let Item::Block(block) = &mut doc.nodes[index].item {
                block.content = Content::Text(text.to_string());
            }
        }
        None => push_block(doc, &name, Content::Text(text.to_string())),
    }
}

fn query_block(doc: &Document) -> &'static str {
    if block_index(doc, "params:query").is_none() && block_index(doc, "query").is_some() {
        "query"
    } else {
        "params:query"
    }
}

/// `url` as (before `?`, query, `#fragment`).
fn split_url(url: &str) -> (&str, Option<&str>, &str) {
    let (rest, fragment) = url.split_at(url.find('#').unwrap_or(url.len()));
    match rest.split_once('?') {
        Some((base, query)) => (base, Some(query), fragment),
        None => (rest, None, fragment),
    }
}

/// Sets the URL and brings the query parameter list in line with it, as Bruno
/// does. Disabled parameters are not part of the URL, so they are kept.
pub fn set_url(doc: &mut Document, url: &str) {
    // A WebSocket or gRPC address has no query or path rows.
    if let Some(block) = crate::protocols::block(doc) {
        return set_field(doc, block, "url", url);
    }
    set_method_field(doc, "url", url);
    let mut rows: Vec<KeyValue> = split_url(url)
        .1
        .unwrap_or_default()
        .split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            KeyValue {
                name: name.to_string(),
                value: value.to_string(),
                enabled: true,
                description: String::new(),
            }
        })
        .collect();
    // The address holds no descriptions: a row keeps the one it had.
    let mut old: Vec<KeyValue> = doc.query_params();
    for row in &mut rows {
        if let Some(at) = old.iter().position(|o| o.enabled && o.name == row.name) {
            row.description = old.remove(at).description;
        }
    }
    rows.extend(doc.query_params().into_iter().filter(|p| !p.enabled));
    let block = query_block(doc);
    set_rows(doc, block, &rows);
    sync_path_params(doc, split_url(url).0);
}

/// One path parameter per `:name` segment, keeping the values already typed.
fn sync_path_params(doc: &mut Document, base: &str) {
    let old = doc.path_params();
    let path = base.split_once("://").map_or(base, |(_, rest)| rest);
    let mut rows: Vec<KeyValue> = Vec::new();
    for name in path.split('/').skip(1).filter_map(|s| s.strip_prefix(':')) {
        if name.is_empty() || rows.iter().any(|r| r.name == name) {
            continue;
        }
        rows.push(
            old.iter()
                .find(|p| p.name == name)
                .cloned()
                .unwrap_or_else(|| KeyValue {
                    name: name.to_string(),
                    value: String::new(),
                    enabled: true,
                    description: String::new(),
                }),
        );
    }
    set_rows(doc, "params:path", &rows);
}

/// Sets the query parameters and rewrites the URL's query from the enabled
/// ones.
pub fn set_query_params(doc: &mut Document, rows: &[KeyValue]) {
    let block = query_block(doc);
    set_rows(doc, block, rows);

    let query = rows
        .iter()
        .filter(|r| r.enabled && !(r.name.is_empty() && r.value.is_empty()))
        .map(|r| {
            let name = r.name.replace('&', "%26").replace('#', "%23");
            let value = r.value.replace('&', "%26").replace('#', "%23");
            format!("{}={value}", name.replace('=', "%3D"))
        })
        .collect::<Vec<_>>()
        .join("&");
    let url = doc.url().unwrap_or_default().to_string();
    let (base, _, fragment) = split_url(&url);
    let url = if query.is_empty() {
        format!("{base}{fragment}")
    } else {
        format!("{base}?{query}{fragment}")
    };
    set_method_field(doc, "url", &url);
}
/// The `app` block of a request or an App; no code and not enabled removes it.
pub fn set_app(doc: &mut Document, code: &str, enabled: bool) {
    if code.is_empty() && !enabled {
        doc.nodes
            .retain(|n| !matches!(&n.item, Item::Block(b) if b.name == "app"));
        return;
    }
    if enabled {
        set_field(doc, "app", "enabled", "true");
    } else if let Some(index) = block_index(doc, "app") {
        if let Item::Block(found) = &mut doc.nodes[index].item {
            if let Content::Dict(entries) = &mut found.content {
                entries.retain(|e| e.key != "enabled");
            }
        }
    }
    set_field(doc, "app", "code", code);
}
