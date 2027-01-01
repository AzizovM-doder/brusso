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
