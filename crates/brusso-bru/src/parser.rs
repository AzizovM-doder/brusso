use crate::ast::{Block, Content, Document, Entry, Item, ListItem, Node, Value};

/// Spaces that indent the lines of a block.
pub(crate) const BLOCK_INDENT: usize = 2;
/// Spaces that indent the lines of a `'''` value inside a block.
pub(crate) const MULTILINE_INDENT: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("line {line}: {message}")]
pub struct ParseError {
    /// 1-based line number.
    pub line: usize,
    pub message: String,
}

/// Parses a request, collection, folder or environment `.bru` file.
pub fn parse(source: &str) -> Result<Document, ParseError> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    parse_spans(source).map(|(document, _)| document)
}

/// Where a node sits in the source, as byte offsets.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Span {
    /// Start of the blank lines before the node.
    pub start: usize,
    /// Start of the node's own first line.
    pub item: usize,
    /// End of the node, including its final newline if the file has one.
    pub end: usize,
}

/// [`parse`], also returning the span of every node. The source must not start
/// with a byte order mark.
pub(crate) fn parse_spans(source: &str) -> Result<(Document, Vec<Span>), ParseError> {
    let crlf = source.contains("\r\n");
    let mut offsets = Vec::new();
    let mut offset = 0;
    let lines: Vec<&str> = source
        .split('\n')
        .map(|line| {
            offsets.push(offset);
            offset += line.len() + 1;
            line.strip_suffix('\r').unwrap_or(line)
        })
        .collect();
    let mut parser = Parser { lines, pos: 0 };
    let mut nodes = Vec::new();
    let mut spans = Vec::new();
    let mut blank = 0;
    let mut start = 0;

    while let Some(line) = parser.peek() {
        if line.trim().is_empty() {
            blank += 1;
            parser.pos += 1;
            continue;
        }
        let first = offsets[parser.pos];
        let item = parser.item()?;
        let end = offsets.get(parser.pos).copied().unwrap_or(source.len());
        nodes.push(Node {
            blank_lines_before: blank,
            item,
        });
        spans.push(Span {
            start,
            item: first,
            end,
        });
        start = end;
        blank = 0;
    }

    Ok((Document { nodes, crlf }, spans))
}

#[derive(Clone, Copy)]
enum Kind {
    Dict,
    Text,
}

/// Unknown block names are kept as text, which preserves them verbatim.
fn kind_of(name: &str) -> Kind {
    const DICTS: &[&str] = &[
        "meta",
        "auth",
        "get",
        "post",
        "put",
        "delete",
        "patch",
        "options",
        "head",
        "connect",
        "trace",
        "http",
        "grpc",
        "ws",
        "headers",
        "metadata",
        "query",
        "params:query",
        "params:path",
        "vars",
        "vars:pre-request",
        "vars:post-response",
        "assert",
        "settings",
        "app",
        "body:form-urlencoded",
        "body:multipart-form",
        "body:file",
        "body:grpc",
        "body:ws",
    ];
    if DICTS.contains(&name)
        || name.starts_with("auth:")
        || name.starts_with("vars:externalsecrets:")
    {
        Kind::Dict
    } else {
        Kind::Text
    }
}

struct Parser<'a> {
    lines: Vec<&'a str>,
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&'a str> {
        self.lines.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<&'a str> {
        let line = self.peek();
        if line.is_some() {
            self.pos += 1;
        }
        line
    }

    fn error_at(&self, index: usize, message: impl Into<String>) -> ParseError {
        ParseError {
            line: index + 1,
            message: message.into(),
        }
    }

    fn item(&mut self) -> Result<Item, ParseError> {
        let start = self.pos;
        let line = self.next().unwrap_or_default().trim();

        for key in ["color", "extends"] {
            if let Some(value) = line
                .strip_prefix(key)
                .and_then(|rest| rest.strip_prefix(':'))
            {
                return Ok(Item::Directive {
                    key: key.to_string(),
                    value: value.trim().to_string(),
                });
            }
        }

        let (name, content) = if let Some(name) = line.strip_suffix('{') {
            let name = self.block_name(start, name)?;
            let content = match kind_of(&name) {
                Kind::Dict => Content::Dict(self.dict(start, &name)?),
                Kind::Text => Content::Text(self.text(start, &name)?),
            };
            (name, content)
        } else if let Some(name) = line.strip_suffix("{}") {
            let name = self.block_name(start, name)?;
            let content = match kind_of(&name) {
                Kind::Dict => Content::Dict(Vec::new()),
                Kind::Text => Content::Text(String::new()),
            };
            (name, content)
        } else if let Some(name) = line.strip_suffix('[') {
            let name = self.block_name(start, name)?;
            let items = self.list_block(start, &name)?;
            (name, Content::List(items))
        } else if let Some((name, inner)) =
            line.strip_suffix(']').and_then(|rest| rest.split_once('['))
        {
            let name = self.block_name(start, name)?;
            let items = list_items(inner, &mut Vec::new());
            (name, Content::List(items))
        } else {
            return Err(self.error_at(start, format!("expected a block, found `{line}`")));
        };

        Ok(Item::Block(Block { name, content }))
    }

    fn block_name(&self, index: usize, raw: &str) -> Result<String, ParseError> {
        let name = raw.trim();
        if name.is_empty() || name.contains(char::is_whitespace) {
            return Err(self.error_at(index, format!("invalid block name `{name}`")));
        }
        Ok(name.to_string())
    }

    fn unclosed(&self, start: usize, name: &str) -> ParseError {
        self.error_at(start, format!("block `{name}` is never closed"))
    }

    fn text(&mut self, start: usize, name: &str) -> Result<String, ParseError> {
        while self.peek() == Some("") {
            self.pos += 1;
        }
        let mut body = Vec::new();
        loop {
            let line = self.next().ok_or_else(|| self.unclosed(start, name))?;
            if is_close(line, '}') {
                return Ok(body.join("\n"));
            }
            body.push(strip_spaces(line, BLOCK_INDENT));
        }
    }

    fn dict(&mut self, start: usize, name: &str) -> Result<Vec<Entry>, ParseError> {
        let mut entries = Vec::new();
        let mut annotations = Vec::new();
        loop {
            let index = self.pos;
            let line = self.next().ok_or_else(|| self.unclosed(start, name))?;
            if is_close(line, '}') {
                if !annotations.is_empty() {
                    return Err(self.error_at(index, "annotation without a following entry"));
                }
                return Ok(entries);
            }
            if line.trim().is_empty() {
                continue;
            }
            if let Some(annotation) = self.annotation(index) {
                annotations.push(annotation);
                continue;
            }
            entries.push(self.entry(index, std::mem::take(&mut annotations))?);
        }
    }

    /// Consumes the annotation starting at `index`, if that line is one.
    /// `@name: value` is a regular entry (a local variable), not an annotation.
    fn annotation(&mut self, index: usize) -> Option<String> {
        let first = self.lines[index].trim();
        let rest = first.strip_prefix('@')?;
        let name_len = rest.find(['(', ')', ' ', '\t', ':']).unwrap_or(rest.len());
        if name_len == 0 {
            return None;
        }
        let args = &rest[name_len..];
        if args.is_empty() {
            self.pos = index + 1;
            return Some(first.to_string());
        }
        let inner = args.strip_prefix('(')?;

        match inner.strip_prefix("'''") {
            Some(opened) if !opened.contains("'''") => {
                let mut text = first.to_string();
                for (offset, line) in self.lines[index + 1..].iter().enumerate() {
                    text.push('\n');
                    text.push_str(strip_spaces(line, BLOCK_INDENT));
                    if line.trim_end().ends_with("''')") {
                        self.pos = index + offset + 2;
                        return Some(text);
                    }
                    if line.contains("'''") {
                        return None;
                    }
                }
                None
            }
            _ if first.ends_with(')') => {
                self.pos = index + 1;
                Some(first.to_string())
            }
            _ => None,
        }
    }

    fn entry(&mut self, index: usize, annotations: Vec<String>) -> Result<Entry, ParseError> {
        let line = self.lines[index].trim();
        let (enabled, rest) = match line.strip_prefix('~') {
            Some(rest) => (false, rest),
            None => (true, line),
        };

        let (key, quoted, raw_value) = match quoted_key(rest) {
            Some((key, value)) => (key, true, value),
            None => {
                let (key, value) = rest.split_once(':').ok_or_else(|| {
                    self.error_at(index, format!("expected `key: value`, found `{line}`"))
                })?;
                (key.trim().to_string(), false, value)
            }
        };
        let raw_value = raw_value.trim();

        let mut trailing = None;
        let value = if raw_value == "'''" {
            let (text, after) = self.multiline(index)?;
            trailing = after;
            Value::Text(text)
        } else if raw_value == "[" {
            match self.inline_list() {
                Some(items) => Value::List(items),
                None => Value::Text(raw_value.to_string()),
            }
        } else {
            Value::Text(raw_value.to_string())
        };

        Ok(Entry {
            annotations,
            key,
            enabled,
            quoted,
            value,
            trailing,
        })
    }

    fn multiline(&mut self, start: usize) -> Result<(String, Option<String>), ParseError> {
        let mut body = Vec::new();
        loop {
            let line = self
                .next()
                .ok_or_else(|| self.error_at(start, "`'''` value is never closed"))?;
            if let Some(after) = line.trim_start().strip_prefix("'''") {
                let after = after.trim();
                let trailing = (!after.is_empty()).then(|| after.to_string());
                return Ok((body.join("\n"), trailing));
            }
            body.push(strip_spaces(line, MULTILINE_INDENT));
        }
    }

    /// The items of `key: [` up to the matching `]`. Leaves the position
    /// untouched when there is no such list.
    fn inline_list(&mut self) -> Option<Vec<String>> {
        let mut items = Vec::new();
        for (offset, line) in self.lines[self.pos..].iter().enumerate() {
            match line.trim() {
                "]" => {
                    self.pos += offset + 1;
                    return Some(items);
                }
                "" => {}
                // Bruno allows only indented words here; anything else means
                // the `[` was an ordinary value.
                item if line.starts_with([' ', '\t']) && is_list_word(item) => {
                    items.push(item.to_string())
                }
                _ => return None,
            }
        }
        None
    }

    fn list_block(&mut self, start: usize, name: &str) -> Result<Vec<ListItem>, ParseError> {
        let mut items = Vec::new();
        let mut annotations = Vec::new();
        loop {
            let index = self.pos;
            let line = self.next().ok_or_else(|| self.unclosed(start, name))?;
            if line.trim() == "]" {
                if !annotations.is_empty() {
                    return Err(self.error_at(index, "annotation without a following item"));
                }
                return Ok(items);
            }
            if let Some(annotation) = self.annotation(index) {
                annotations.push(annotation);
                continue;
            }
            items.extend(list_items(line, &mut annotations));
        }
    }
}

fn is_list_word(item: &str) -> bool {
    item.chars()
        .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
}

/// Splits `a, ~b, "c,d"`. Pending annotations go to the first item.
fn list_items(line: &str, annotations: &mut Vec<String>) -> Vec<ListItem> {
    let mut parts = Vec::new();
    let (mut start, mut quoted, mut escaped) = (0, false, false);
    for (index, c) in line.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            ',' if !quoted => {
                parts.push(&line[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(&line[start..]);

    parts
        .into_iter()
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .map(|part| {
            let (enabled, name) = match part.strip_prefix('~') {
                Some(name) => (false, name),
                None => (true, part),
            };
            ListItem {
                annotations: std::mem::take(annotations),
                name: name.to_string(),
                enabled,
            }
        })
        .collect()
}

/// Reads `"key":` and returns the unescaped key and what follows the colon.
fn quoted_key(line: &str) -> Option<(String, &str)> {
    let inner = line.strip_prefix('"')?;
    let mut key = String::new();
    let mut chars = inner.char_indices().peekable();
    while let Some((index, c)) = chars.next() {
        match c {
            '\\' if matches!(chars.peek(), Some((_, '"'))) => {
                key.push('"');
                chars.next();
            }
            '"' => {
                let value = inner[index + 1..].trim_start().strip_prefix(':')?;
                return Some((key, value));
            }
            _ => key.push(c),
        }
    }
    None
}

/// A closing delimiter counts only at the start of a line.
fn is_close(line: &str, delimiter: char) -> bool {
    line.starts_with(delimiter) && line.trim_end().len() == 1
}

fn strip_spaces(line: &str, max: usize) -> &str {
    let count = line.bytes().take(max).take_while(|b| *b == b' ').count();
    &line[count..]
}
