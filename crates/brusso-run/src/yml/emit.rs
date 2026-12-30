//! Writes YAML the way Bruno's own writer lays it out: sequences indented
//! under their key, a blank line between the top-level blocks, double quotes
//! where quotes are needed and `|-` for text with several lines.
//!
//! Every scalar is checked by reading it back, so a clever string cannot turn
//! into a number, a mapping or a comment.

use serde_yaml_ng::{Mapping, Value};

/// The top-level keys Bruno puts a blank line before.
const SPACED: &[&str] = &[
    "info",
    "http",
    "graphql",
    "grpc",
    "websocket",
    "runtime",
    "settings",
    "examples",
    "docs",
    "request",
];

pub(super) fn emit(value: &Value) -> Result<String, String> {
    let Value::Mapping(map) = value else {
        return Err("a YAML file must hold a mapping".to_string());
    };
    let mut out = String::new();
    for (index, (key, value)) in map.iter().enumerate() {
        if index > 0 && key.as_str().is_some_and(|k| SPACED.contains(&k)) {
            out.push('\n');
        }
        entry(&mut out, 0, key, value)?;
    }
    // What was written must read back as what was meant.
    let read: Value = serde_yaml_ng::from_str(&out).map_err(|e| e.to_string())?;
    if &read != value {
        return Err("the YAML would not read back the same".to_string());
    }
    Ok(out)
}

fn entry(out: &mut String, indent: usize, key: &Value, value: &Value) -> Result<(), String> {
    pad(out, indent);
    out.push_str(&key_text(key)?);
    out.push(':');
    node(out, indent, value)
}

/// What follows `key:` or `-`.
fn node(out: &mut String, indent: usize, value: &Value) -> Result<(), String> {
    match value {
        Value::Mapping(map) if !map.is_empty() => {
            out.push('\n');
            mapping(out, indent + 2, map)
        }
        Value::Sequence(items) if !items.is_empty() => {
            out.push('\n');
            sequence(out, indent + 2, items)
        }
        _ => {
            out.push(' ');
            out.push_str(&scalar(value, indent + 2)?);
            out.push('\n');
            Ok(())
        }
    }
}

fn mapping(out: &mut String, indent: usize, map: &Mapping) -> Result<(), String> {
    for (key, value) in map {
        entry(out, indent, key, value)?;
    }
    Ok(())
}

fn sequence(out: &mut String, indent: usize, items: &[Value]) -> Result<(), String> {
    for item in items {
        pad(out, indent);
        out.push('-');
        match item {
            // The first pair sits on the dash line.
            Value::Mapping(map) if !map.is_empty() => {
                let mut inner = String::new();
                mapping(&mut inner, indent + 2, map)?;
                out.push(' ');
                out.push_str(&inner[indent + 2..]);
            }
            other => node(out, indent, other)?,
        }
    }
    Ok(())
}

fn pad(out: &mut String, indent: usize) {
    out.extend(std::iter::repeat_n(' ', indent));
}

fn key_text(key: &Value) -> Result<String, String> {
    match key {
        Value::String(s) if !s.contains('\n') => Ok(scalar(key, 0)?),
        Value::Bool(_) | Value::Number(_) => Ok(scalar(key, 0)?),
        _ => Err("an unsupported mapping key".to_string()),
    }
}

fn reads_as(text: &str, value: &str) -> bool {
    matches!(
        serde_yaml_ng::from_str::<Mapping>(text),
        Ok(map) if map.get("k").and_then(Value::as_str) == Some(value)
    )
}

fn scalar(value: &Value, indent: usize) -> Result<String, String> {
    Ok(match value {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::Mapping(_) => "{}".to_string(),
        Value::Sequence(_) => "[]".to_string(),
        Value::String(s) => string(s, indent)?,
        Value::Tagged(_) => return Err("YAML tags are not supported".to_string()),
    })
}

fn string(s: &str, indent: usize) -> Result<String, String> {
    if s.contains('\n') {
        if let Some(block) = literal(s, indent) {
            return Ok(block);
        }
    } else if !s.is_empty() && s.trim() == s && reads_as(&format!("k: {s}\n"), s) {
        return Ok(s.to_string());
    }
    let quoted = serde_json::to_string(s).map_err(|e| e.to_string())?;
    // Bruno prefers single quotes when the text itself holds double quotes.
    if s.contains('"') && !s.contains('\'') && !s.contains(['\n', '\r', '\t', '\\']) {
        let single = format!("'{s}'");
        if reads_as(&format!("k: {single}\n"), s) {
            return Ok(single);
        }
    }
    if reads_as(&format!("k: {quoted}\n"), s) {
        return Ok(quoted);
    }
    // Characters JSON leaves alone but YAML does not allow in quotes.
    let escaped: String = quoted
        .chars()
        .map(|c| match c {
            '\u{7f}'..='\u{9f}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{feff}'
            | '\u{fffe}'
            | '\u{ffff}' => {
                format!("\\u{:04x}", c as u32)
            }
            c => c.to_string(),
        })
        .collect();
    Ok(escaped)
}

/// `|-` (no final newline) or `|` (exactly one), when the text allows it.
fn literal(s: &str, indent: usize) -> Option<String> {
    let body = s.strip_suffix('\n').unwrap_or(s);
    if body.ends_with('\n') || body.starts_with([' ', '\t', '\n']) {
        return None;
    }
    let mut block = String::from(if body.len() == s.len() { "|-" } else { "|" });
    for line in body.split('\n') {
        block.push('\n');
        if !line.is_empty() {
            pad(&mut block, indent);
            block.push_str(line);
        }
    }
    let check = block.clone() + "\n";
    let read: Value = serde_yaml_ng::from_str(&format!(
        "k: {}",
        // The check is made at the same depth the block is written at.
        check
    ))
    .ok()?;
    (read.get("k")?.as_str()? == s).then_some(block)
}
