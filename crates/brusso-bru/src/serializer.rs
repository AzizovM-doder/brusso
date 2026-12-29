use crate::ast::{Block, Content, Document, Entry, Item, ListItem, Value};

/// The document holds something the `.bru` syntax cannot express. Writing it
/// anyway would corrupt the file, so nothing is produced.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("cannot write `{key}` in block `{block}`: {reason}")]
pub struct SerializeError {
    pub block: String,
    pub key: String,
    pub reason: &'static str,
}

impl Document {
    /// Renders the document as `.bru` text.
    pub fn to_bru(&self) -> Result<String, SerializeError> {
        let mut out = String::new();
        for node in &self.nodes {
            for _ in 0..node.blank_lines_before {
                out.push('\n');
            }
            match &node.item {
                Item::Directive { key, value } => {
                    out.push_str(&format!("{key}: {value}\n"));
                }
                Item::Block(block) => write_block(&mut out, block)?,
            }
        }
        if self.crlf {
            out = out.replace('\n', "\r\n");
        }
        Ok(out)
    }
}

fn write_block(out: &mut String, block: &Block) -> Result<(), SerializeError> {
    let name = &block.name;
    match &block.content {
        Content::Dict(entries) => {
            out.push_str(&format!("{name} {{\n"));
            for entry in entries {
                write_entry(out, name, entry)?;
            }
            out.push_str("}\n");
        }
        Content::Text(text) => {
            out.push_str(&format!("{name} {{\n"));
            if !text.is_empty() {
                push_indented(out, text, 2);
            }
            out.push_str("}\n");
        }
        Content::List(items) => {
            out.push_str(&format!("{name} [\n"));
            for (index, item) in items.iter().enumerate() {
                write_list_item(out, item, index + 1 < items.len());
            }
            out.push_str("]\n");
        }
    }
    Ok(())
}

fn write_entry(out: &mut String, block: &str, entry: &Entry) -> Result<(), SerializeError> {
    let fail = |reason| SerializeError {
        block: block.to_string(),
        key: entry.key.clone(),
        reason,
    };
    if entry.key.contains('\n') {
        return Err(fail("the key contains a newline"));
    }

    for annotation in &entry.annotations {
        push_indented(out, annotation, 2);
    }

    out.push_str("  ");
    if !entry.enabled {
        out.push('~');
    }
    if entry.quoted || needs_quotes(block, &entry.key) {
        out.push('"');
        out.push_str(&entry.key.replace('"', "\\\""));
        out.push('"');
    } else {
        out.push_str(&entry.key);
    }
    out.push_str(": ");

    match &entry.value {
        Value::List(items) => {
            out.push_str("[\n");
            for item in items {
                out.push_str(&format!("    {item}\n"));
            }
            out.push_str("  ]");
        }
        Value::Text(text) if text.contains('\n') => {
            if text
                .lines()
                .any(|line| line.trim_start().starts_with("'''"))
            {
                return Err(fail("a line of the value starts with `'''`"));
            }
            out.push_str("'''\n");
            push_indented(out, text, 4);
            // Bruno puts the closing quotes of a multiline URL in column 0.
            if entry.key != "url" {
                out.push_str("  ");
            }
            out.push_str("'''");
        }
        Value::Text(text) => {
            if text.trim() == "'''" {
                return Err(fail("a value cannot be just `'''`"));
            }
            out.push_str(text);
        }
    }
    if let Some(trailing) = &entry.trailing {
        out.push(' ');
        out.push_str(trailing);
    }
    out.push('\n');
    Ok(())
}

fn write_list_item(out: &mut String, item: &ListItem, comma: bool) {
    for annotation in &item.annotations {
        push_indented(out, annotation, 2);
    }
    out.push_str("  ");
    if !item.enabled {
        out.push('~');
    }
    out.push_str(&item.name);
    if comma {
        out.push(',');
    }
    out.push('\n');
}

/// Bruno quotes such keys in these blocks only; a `:` would split the pair
/// anywhere.
fn needs_quotes(block: &str, key: &str) -> bool {
    let quoting_block = matches!(
        block,
        "headers" | "query" | "params:query" | "body:form-urlencoded" | "body:multipart-form"
    );
    let wanted = key.contains(':') || (quoting_block && key.contains(['"', '{', '}', ' ']));
    // `"a\"` would read as an escaped quote, so such a key stays bare.
    wanted && !key.ends_with('\\')
}

/// Writes every line of `text` indented and newline-terminated.
fn push_indented(out: &mut String, text: &str, spaces: usize) {
    for line in text.split('\n') {
        for _ in 0..spaces {
            out.push(' ');
        }
        out.push_str(line);
        out.push('\n');
    }
}
