//! WebSocket requests: the `ws` block and the saved `body:ws` messages.

use brusso_bru::{Block, Content, Document, Entry, Item, Node};

/// One message kept in the request file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Message {
    pub name: String,
    /// `json`, `xml` or `text`.
    pub kind: String,
    pub content: String,
}

pub fn is_websocket(doc: &Document) -> bool {
    matches!(doc.get("meta", "type"), Some("ws" | "websocket"))
}

pub fn url(doc: &Document) -> &str {
    doc.get("ws", "url").unwrap_or_default()
}

fn is_message(node: &Node) -> bool {
    matches!(&node.item, Item::Block(block) if block.name == "body:ws")
}

/// The saved messages, in file order.
pub fn messages(doc: &Document) -> Vec<Message> {
    doc.nodes
        .iter()
        .filter_map(|node| match &node.item {
            Item::Block(Block {
                name,
                content: Content::Dict(entries),
            }) if name == "body:ws" => {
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
    let at = doc
        .nodes
        .iter()
        .position(is_message)
        .unwrap_or(doc.nodes.len());
    doc.nodes.retain(|node| !is_message(node));
    let at = at.min(doc.nodes.len());
    let blocks = messages.iter().map(|message| Node {
        blank_lines_before: 1,
        item: Item::Block(Block {
            name: "body:ws".to_string(),
            content: Content::Dict(vec![
                Entry::new("name", message.name.as_str()),
                Entry::new("type", message.kind.as_str()),
                Entry::new("content", message.content.as_str()),
            ]),
        }),
    });
    doc.nodes.splice(at..at, blocks);
}
