//! WebSocket and gRPC requests: their settings block and saved messages.

use brusso_bru::{Block, Content, Document, Entry, Item, Node};

/// One message kept in the request file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Message {
    pub name: String,
    /// `json`, `xml` or `text`; empty for gRPC, whose messages are JSON.
    pub kind: String,
    pub content: String,
}

pub fn is_websocket(doc: &Document) -> bool {
    matches!(doc.get("meta", "type"), Some("ws" | "websocket"))
}

pub fn is_grpc(doc: &Document) -> bool {
    doc.get("meta", "type") == Some("grpc")
}

/// The block holding the address: `ws` or `grpc`; `None` for HTTP.
pub fn block(doc: &Document) -> Option<&'static str> {
    if is_websocket(doc) {
        Some("ws")
    } else if is_grpc(doc) {
        Some("grpc")
    } else {
        None
    }
}

/// The address, empty for an HTTP request.
pub fn url(doc: &Document) -> &str {
    block(doc)
        .and_then(|block| doc.get(block, "url"))
        .unwrap_or_default()
}

fn message_block(doc: &Document) -> &'static str {
    if is_grpc(doc) {
        "body:grpc"
    } else {
        "body:ws"
    }
}

/// The saved messages, in file order.
pub fn messages(doc: &Document) -> Vec<Message> {
    let wanted = message_block(doc);
    doc.nodes
        .iter()
        .filter_map(|node| match &node.item {
            Item::Block(Block {
                name,
                content: Content::Dict(entries),
            }) if name == wanted => {
                let value = |key: &str| {
                    entries
                        .iter()
                        .find(|e| e.key == key)
                        .map(|e| e.text().to_string())
                        .unwrap_or_default()
                };
                Some(Message {
                    name: value("name"),
                    kind: value("type"),
                    content: value("content"),
                })
            }
            _ => None,
        })
        .collect()
}

/// Replaces the saved messages, leaving everything else where it is.
pub fn set_messages(doc: &mut Document, messages: &[Message]) {
    let wanted = message_block(doc);
    let is_message = |node: &Node| matches!(&node.item, Item::Block(block) if block.name == wanted);
    let at = doc
        .nodes
        .iter()
        .position(is_message)
        .unwrap_or(doc.nodes.len());
    doc.nodes.retain(|node| !is_message(node));
    let at = at.min(doc.nodes.len());
    let blocks = messages.iter().map(|message| {
        let mut entries = vec![Entry::new("name", message.name.as_str())];
        if wanted == "body:ws" {
            entries.push(Entry::new("type", message.kind.as_str()));
        }
        entries.push(Entry::new("content", message.content.as_str()));
        Node {
            blank_lines_before: 1,
            item: Item::Block(Block {
                name: wanted.to_string(),
                content: Content::Dict(entries),
            }),
        }
    });
    doc.nodes.splice(at..at, blocks);
}
