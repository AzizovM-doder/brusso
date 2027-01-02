//! Text shown in the response pane.

use std::borrow::Cow;

/// More than this is cut off, to keep the editor responsive and memory low.
pub const MAX_DISPLAY: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayBody {
    pub text: String,
    /// Highlighting language.
    pub language: &'static str,
    /// Set when `text` is not the whole body as received.
    pub note: Option<String>,
}

/// `512 B`, `1.25 KB`, `3.40 MB`.
pub fn format_size(bytes: usize) -> String {
    const KB: f64 = 1024.0;
    match bytes {
        0..1024 => format!("{bytes}B"),
        1024..1_048_576 => format!("{:.2}KB", bytes as f64 / KB),
        _ => format!("{:.2}MB", bytes as f64 / (KB * KB)),
    }
}

/// A time as Bruno writes it: "15ms", or "1.23s" from a second up.
pub fn format_duration(ms: u128) -> String {
    if ms < 1000 {
        format!("{ms}ms")
    } else {
        format!("{:.2}s", ms as f64 / 1000.)
    }
}

/// Pretty-prints JSON and cuts off very large bodies.
pub fn display_body(content_type: Option<&str>, body: &[u8]) -> DisplayBody {
    let content_type = content_type.unwrap_or_default().to_ascii_lowercase();
    // A NUL byte does not occur in text a person would read.
    if body.iter().take(8192).any(|&b| b == 0) {
        return DisplayBody {
            text: String::new(),
            language: "text",
            note: Some(format!("Binary body, {}", format_size(body.len()))),
        };
    }

    let cut = body.len().min(MAX_DISPLAY);
    let mut text: Cow<'_, str> = String::from_utf8_lossy(&body[..cut]);
    let mut language = "text";
    if cut == body.len() {
        if let Some(pretty) = pretty_json(&text) {
            text = Cow::Owned(pretty);
            language = "json";
        }
    } else if content_type.contains("json") {
        language = "json";
    }
    if language == "text" {
        if content_type.contains("html") {
            language = "html";
        } else if content_type.contains("xml") {
            language = "xml";
        }
    }
    let note = (cut < body.len()).then(|| {
        format!(
            "Showing the first {} of {}",
            format_size(cut),
            format_size(body.len())
        )
    });
    DisplayBody {
        text: text.into_owned(),
        language,
        note,
    }
}

/// Re-indents JSON without rewriting any value, so large numbers, key order and
/// escapes stay as the server sent them. `None` if `text` is not JSON.
pub fn pretty_json(text: &str) -> Option<String> {
    serde_json::from_str::<serde::de::IgnoredAny>(text).ok()?;

    let mut out = String::with_capacity(text.len() * 2);
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    // An opening bracket whose line break waits for the first item.
    let mut opened = false;
    let newline = |out: &mut String, depth: usize| {
        out.push('\n');
        out.extend(std::iter::repeat_n("  ", depth.min(64)));
    };
    for c in text.chars() {
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }
        if c.is_ascii_whitespace() {
            continue;
        }
        let closing = c == '}' || c == ']';
        if opened && !closing {
            newline(&mut out, depth);
        }
        if closing {
            depth = depth.saturating_sub(1);
            if !opened {
                newline(&mut out, depth);
            }
        }
        opened = false;
        match c {
            '{' | '[' => {
                out.push(c);
                depth += 1;
                opened = true;
            }
            ',' => {
                out.push(c);
                newline(&mut out, depth);
            }
            ':' => out.push_str(": "),
            '"' => {
                out.push(c);
                in_string = true;
            }
            _ => out.push(c),
        }
    }
    Some(out)
}

/// [`pretty_json`] for a request body, where `{{variables}}` may stand in place
/// of a value. `None` if it is still not JSON.
pub fn pretty_template(text: &str) -> Option<String> {
    // Variables outside strings are swapped for a number no body contains.
    let mut plain = String::with_capacity(text.len());
    let mut variables = Vec::new();
    let mut in_string = false;
    let mut escaped = false;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if !in_string && rest.starts_with("{{") {
            if let Some(end) = rest.find("}}") {
                let variable = &rest[..end + 2];
                if !variable[2..end].contains(['{', '"', '\n']) {
                    plain.push_str(&format!("9007199254{:06}", variables.len()));
                    variables.push(variable);
                    rest = &rest[end + 2..];
                    continue;
                }
            }
        }
        match c {
            _ if escaped => escaped = false,
            '\\' if in_string => escaped = true,
            '"' => in_string = !in_string,
            _ => {}
        }
        plain.push(c);
        rest = &rest[c.len_utf8()..];
    }
    let mut pretty = pretty_json(&plain)?;
    for (i, variable) in variables.iter().enumerate() {
        pretty = pretty.replacen(&format!("9007199254{i:06}"), variable, 1);
    }
    Some(pretty)
}
/// The ways Bruno's response pane can write a body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Json,
    Html,
    Xml,
    JavaScript,
    Raw,
    Hex,
    Base64,
}

impl Format {
    /// Bruno's menu: the structured ones, then after a line the raw ones.
    pub const STRUCTURED: [Format; 4] =
        [Format::Json, Format::Html, Format::Xml, Format::JavaScript];
    pub const PLAIN: [Format; 3] = [Format::Raw, Format::Hex, Format::Base64];

    pub fn label(self) -> &'static str {
        match self {
            Format::Json => "JSON",
            Format::Html => "HTML",
            Format::Xml => "XML",
            Format::JavaScript => "JavaScript",
            Format::Raw => "Raw",
            Format::Hex => "Hex",
            Format::Base64 => "Base64",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Format::Json => "braces",
            Format::Html => "code",
            Format::Xml => "file-code",
            Format::JavaScript => "brand-javascript",
            Format::Raw => "file-text",
            Format::Hex => "hexagons",
            Format::Base64 => "binary-tree",
        }
    }

    /// What Bruno shows first for a content type, and whether as a preview.
    pub fn of(content_type: Option<&str>) -> (Format, bool) {
        let mime = content_type
            .unwrap_or_default()
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        let (kind, sub) = mime.split_once('/').unwrap_or((&mime, ""));
        let is = |name: &str| sub == name || sub.ends_with(&format!("+{name}"));
        match kind {
            "text" if sub == "html" => (Format::Html, true),
            "application" | "text" if is("json") => (Format::Json, false),
            "application" | "text" if is("xml") => (Format::Xml, false),
            "application" | "text" if sub == "javascript" => (Format::JavaScript, false),
            "image" | "audio" | "video" => (Format::Base64, true),
            "application" if sub == "pdf" => (Format::Base64, true),
            _ => (Format::Raw, false),
        }
    }
}

/// The body written as `format`, cut off when it is very large.
pub fn display_as(format: Format, body: &[u8]) -> DisplayBody {
    let cut = body.len().min(MAX_DISPLAY);
    // A dump is several times the size of what it shows.
    let cut = match format {
        Format::Hex => cut.min(MAX_DISPLAY / 5),
        Format::Base64 => cut.min(MAX_DISPLAY / 4 * 3),
        _ => cut,
    };
    let language = match format {
        Format::Json => "json",
        Format::Xml => "xml",
        Format::Html => "html",
        Format::JavaScript => "javascript",
        Format::Raw | Format::Hex | Format::Base64 => "text",
    };
    let text = write_as(format, &body[..cut]);
    DisplayBody {
        text,
        language,
        note: (cut < body.len()).then(|| {
            format!(
                "Showing the first {} of {}",
                format_size(cut),
                format_size(body.len())
            )
        }),
    }
}

/// The whole body written as `format`.
pub fn write_as(format: Format, body: &[u8]) -> String {
    let text = || String::from_utf8_lossy(body).into_owned();
    match format {
        Format::Json => {
            let text = text();
            pretty_json(&text).unwrap_or(text)
        }
        Format::Xml => pretty_xml(&text()),
        Format::Html | Format::JavaScript | Format::Raw => text(),
        Format::Hex => hex_view(body),
        Format::Base64 => base64(body),
    }
}

/// Bruno's dump: the address, sixteen bytes, and the letters among them.
fn hex_view(body: &[u8]) -> String {
    let mut out = String::new();
    for (row, bytes) in body.chunks(16).enumerate() {
        let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02X}")).collect();
        let letters: String = bytes
            .iter()
            .map(|&b| {
                if (32..=126).contains(&b) {
                    b as char
                } else {
                    '.'
                }
            })
            .collect();
        out.push_str(&format!(
            "{:08x}: {:<48} {letters}\n",
            row * 16,
            hex.join(" ")
        ));
    }
    out
}

fn base64(body: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(body.len().div_ceil(3) * 4);
    for chunk in body.chunks(3) {
        let n = (0..3).fold(0u32, |n, i| n << 8 | u32::from(*chunk.get(i).unwrap_or(&0)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// One tag or run of text of an XML document.
enum Piece<'a> {
    Open(&'a str),
    Close(&'a str),
    /// A comment, a declaration, CDATA or a tag that closes itself.
    Alone(&'a str),
    Text(&'a str),
}

fn pieces(mut text: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    while !text.is_empty() {
        let end = if text.starts_with("<!--") {
            text.find("-->").map(|i| i + 3)
        } else if text.starts_with("<![CDATA[") {
            text.find("]]>").map(|i| i + 3)
        } else if text.starts_with('<') {
            // A `>` inside quotes is part of an attribute.
            let mut quote = None;
            text.char_indices()
                .find(|&(_, c)| match quote {
                    Some(q) => {
                        if c == q {
                            quote = None;
                        }
                        false
                    }
                    None => {
                        if c == '"' || c == '\'' {
                            quote = Some(c);
                        }
                        c == '>'
                    }
                })
                .map(|(i, _)| i + 1)
        } else {
            text.find('<')
        };
        let (piece, rest) = text.split_at(end.unwrap_or(text.len()));
        text = rest;
        if !piece.starts_with('<') {
            if !piece.trim().is_empty() {
                out.push(Piece::Text(piece.trim()));
            }
        } else if piece.starts_with("</") {
            out.push(Piece::Close(piece));
        } else if piece.starts_with("<!") || piece.starts_with("<?") || piece.ends_with("/>") {
            out.push(Piece::Alone(piece));
        } else {
            out.push(Piece::Open(piece));
        }
    }
    out
}

/// Indents XML by four spaces; an element with only text stays on one line.
fn pretty_xml(text: &str) -> String {
    let pieces = pieces(text);
    let mut lines: Vec<String> = Vec::new();
    let mut depth = 0usize;
    let mut i = 0;
    while i < pieces.len() {
        let indent = "    ".repeat(depth.min(64));
        match (&pieces[i], pieces.get(i + 1), pieces.get(i + 2)) {
            (Piece::Open(open), Some(Piece::Text(inner)), Some(Piece::Close(close))) => {
                lines.push(format!("{indent}{open}{inner}{close}"));
                i += 2;
            }
            (Piece::Open(open), Some(Piece::Close(close)), _) => {
                lines.push(format!("{indent}{open}{close}"));
                i += 1;
            }
            (Piece::Open(open), ..) => {
                lines.push(format!("{indent}{open}"));
                depth += 1;
            }
            (Piece::Close(close), ..) => {
                depth = depth.saturating_sub(1);
                lines.push(format!("{}{close}", "    ".repeat(depth.min(64))));
            }
            (Piece::Alone(piece) | Piece::Text(piece), ..) => {
                lines.push(format!("{indent}{piece}"));
            }
        }
        i += 1;
    }
    lines.join("\n")
}

#[cfg(test)]
mod format_tests {
    use super::{display_as, Format};

    fn shown(format: Format, body: &str) -> String {
        display_as(format, body.as_bytes()).text
    }

    #[test]
    fn formats_as_bruno_does() {
        assert_eq!(
            shown(Format::Hex, "Hi"),
            format!("00000000: {:<48} Hi\n", "48 69")
        );
        assert_eq!(shown(Format::Base64, "Hello"), "SGVsbG8=");
        assert_eq!(shown(Format::Base64, "Hell"), "SGVsbA==");
        assert_eq!(shown(Format::Base64, "Hel"), "SGVs");
        assert_eq!(
            shown(
                Format::Xml,
                "<?xml version=\"1.0\"?><a x=\">\"><b>1</b><c/><d></d></a>"
            ),
            "<?xml version=\"1.0\"?>\n<a x=\">\">\n    <b>1</b>\n    <c/>\n    <d></d>\n</a>"
        );
        // A broken document is still shown.
        assert_eq!(shown(Format::Xml, "<a><b"), "<a>\n    <b");
    }

    #[test]
    fn picks_the_format_of_a_content_type() {
        assert_eq!(
            Format::of(Some("application/problem+json; charset=utf-8")),
            (Format::Json, false)
        );
        assert_eq!(Format::of(Some("text/html")), (Format::Html, true));
        assert_eq!(Format::of(Some("image/svg+xml")), (Format::Base64, true));
        assert_eq!(
            Format::of(Some("application/atom+xml")),
            (Format::Xml, false)
        );
        assert_eq!(Format::of(Some("text/plain")), (Format::Raw, false));
        assert_eq!(Format::of(None), (Format::Raw, false));
    }
}
