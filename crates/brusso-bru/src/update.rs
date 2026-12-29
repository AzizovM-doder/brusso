//! Writes an edited document over the text it was read from.
//!
//! Blocks that did not change are copied from the original text byte for byte,
//! so their layout, and anything the parser does not model, survives. The
//! result is parsed again before it is returned: text that would not read back
//! as the edited document is never handed to the caller.

use crate::ast::{Block, Content, Document, Entry, Item, Node, Value};
use crate::parser::{parse_spans, ParseError};
use crate::serializer::SerializeError;

/// Why an edited document cannot be written.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UpdateError {
    #[error("the original text is not valid: {0}")]
    Original(#[from] ParseError),
    #[error(transparent)]
    Serialize(#[from] SerializeError),
    #[error("block `{0}` would not read back the same")]
    Mismatch(String),
}

const BOM: char = '\u{feff}';

impl Document {
    /// Renders the document as the new content of the file holding `original`.
    ///
    /// ```
    /// let original = "get {\n      url: a\n}\n\ndocs {\n keep me\n}\n";
    /// let doc = brusso_bru::parse(original).unwrap();
    /// assert_eq!(doc.update(original).unwrap(), original);
    /// ```
    pub fn update(&self, original: &str) -> Result<String, UpdateError> {
        let body = original.strip_prefix(BOM).unwrap_or(original);
        let (old, spans) = parse_spans(body)?;
        let newline = if old.crlf { "\r\n" } else { "\n" };

        let mut used = vec![false; old.nodes.len()];
        let mut next = 0;
        let mut out = String::new();
        for node in &self.nodes {
            // The same block, preferably the one following the last match.
            let found = (next..old.nodes.len())
                .chain(0..next)
                .find(|&i| !used[i] && old.nodes[i].item == node.item);
            // The last block of a file may lack its newline.
            if !out.is_empty() && !out.ends_with('\n') {
                out.push_str(newline);
            }
            match found {
                Some(i) => {
                    used[i] = true;
                    next = i + 1;
                    let span = spans[i];
                    if old.nodes[i].blank_lines_before == node.blank_lines_before {
                        out.push_str(&body[span.start..span.end]);
                    } else {
                        out.push_str(&newline.repeat(node.blank_lines_before));
                        out.push_str(&body[span.item..span.end]);
                    }
                }
                None => {
                    let single = Document {
                        nodes: vec![node.clone()],
                        crlf: old.crlf,
                    };
                    out.push_str(&single.to_bru()?);
                }
            }
        }
        // Blank lines at the end of the file.
        let tail = &body[spans.last().map_or(0, |s| s.end)..];
        if !self.nodes.is_empty() || old.nodes.is_empty() {
            out.push_str(tail);
        }

        let (written, _) = parse_spans(&out).map_err(|_| self.first_mismatch(None))?;
        if written.nodes.len() != self.nodes.len()
            || !written.nodes.iter().zip(&self.nodes).all(same_meaning)
        {
            return Err(self.first_mismatch(Some(&written)));
        }

        if original.starts_with(BOM) {
            out.insert(0, BOM);
        }
        Ok(out)
    }

    /// Names the block to blame for a failed read-back.
    fn first_mismatch(&self, written: Option<&Document>) -> UpdateError {
        let bad = self.nodes.iter().enumerate().find(|(i, node)| {
            let read = written.and_then(|w| w.nodes.get(*i));
            match read {
                Some(read) => !same_meaning((read, node)),
                None => {
                    let single = Document {
                        nodes: vec![(*node).clone()],
                        crlf: false,
                    };
                    let again = single.to_bru().ok().and_then(|t| parse_spans(&t).ok());
                    !again.is_some_and(|(d, _)| {
                        d.nodes.len() == 1 && same_meaning((&d.nodes[0], node))
                    })
                }
            }
        });
        let name = match bad.map(|(_, node)| &node.item) {
            Some(Item::Block(block)) => block.name.clone(),
            Some(Item::Directive { key, .. }) => key.clone(),
            None => "?".to_string(),
        };
        UpdateError::Mismatch(name)
    }
}

/// Equal in everything Bruno reads. Spacing around keys and values is ignored,
/// as both parsers trim it.
fn same_meaning((read, wanted): (&Node, &Node)) -> bool {
    match (&read.item, &wanted.item) {
        (Item::Block(a), Item::Block(b)) => same_block(a, b),
        (
            Item::Directive { key, value },
            Item::Directive {
                key: k,
                value: wanted,
            },
        ) => key == k && value.trim() == wanted.trim(),
        _ => false,
    }
}

fn same_block(read: &Block, wanted: &Block) -> bool {
    if read.name != wanted.name {
        return false;
    }
    match (&read.content, &wanted.content) {
        (Content::Dict(a), Content::Dict(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_entry(a, b))
        }
        (a, b) => a == b,
    }
}

fn same_entry(read: &Entry, wanted: &Entry) -> bool {
    let same_value = match (&read.value, &wanted.value) {
        (Value::Text(a), Value::Text(b)) => a.trim() == b.trim(),
        (a, b) => a == b,
    };
    same_value
        && read.key.trim() == wanted.key.trim()
        && read.enabled == wanted.enabled
        && read.annotations == wanted.annotations
        && read.trailing == wanted.trailing
}
