//! Reading a `curl` command, as copied from a browser or from API docs.
//!
//! Only the command's text is read: `@file` arguments name files, which are
//! never opened here.

use brusso_bru::KeyValue;

/// What a `curl` command would send.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Curl {
    /// Upper case.
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Body,
    /// From `-u`.
    pub basic: Option<(String, String)>,
    /// Options that change the request and were not understood.
    pub ignored: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Body {
    #[default]
    None,
    Json(String),
    Xml(String),
    Text(String),
    Form(Vec<KeyValue>),
    Multipart(Vec<Part>),
    /// `--data-binary @path`.
    File(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub name: String,
    pub value: String,
    /// `value` is a path.
    pub file: bool,
    pub content_type: Option<String>,
}

/// Options that take a value and do not change what is sent.
const SKIPPED_WITH_VALUE: &[&str] = &[
    "-o",
    "--output",
    "-m",
    "--max-time",
    "--connect-timeout",
    "-w",
    "--write-out",
    "--retry",
    "--retry-delay",
    "-D",
    "--dump-header",
    "-c",
    "--cookie-jar",
    "--max-redirs",
];

/// Options that take a value and do change the request, not supported here.
const IGNORED_WITH_VALUE: &[&str] = &[
    "-x",
    "--proxy",
    "-E",
    "--cert",
    "--key",
    "--cacert",
    "--capath",
    "--resolve",
    "--connect-to",
    "-T",
    "--upload-file",
    "-K",
    "--config",
    "--oauth2-bearer",
    "--unix-socket",
    "--aws-sigv4",
];

/// Flags that leave the request as it is.
const HARMLESS_FLAGS: &[&str] = &[
    "-k",
    "--insecure",
    "-L",
    "--location",
    "-s",
    "--silent",
    "-S",
    "--show-error",
    "-v",
    "--verbose",
    "-i",
    "--include",
    "-f",
    "--fail",
    "--compressed",
    "-g",
    "--globoff",
    "-N",
    "--no-buffer",
    "--http1.1",
    "--http2",
];

/// Short options whose value may be glued on, as in `-XPOST`.
const SHORT_WITH_VALUE: &str = "XHdFubAeomwDcxETK";

/// Splits a command line the way a POSIX shell would, without expanding
/// anything. Also understands bash's `$'…'`.
fn words(command: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut chars = command.chars().peekable();
    let unterminated = || "a quote is not closed".to_string();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\r' | '\n' => {
                if started {
                    out.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            '\'' => {
                started = true;
                loop {
                    match chars.next().ok_or_else(unterminated)? {
                        '\'' => break,
                        c => word.push(c),
                    }
                }
            }
            '"' => {
                started = true;
                loop {
                    match chars.next().ok_or_else(unterminated)? {
                        '"' => break,
                        '\\' => match chars.next().ok_or_else(unterminated)? {
                            c @ ('"' | '\\' | '$' | '`') => word.push(c),
                            '\n' => {}
                            c => {
                                word.push('\\');
                                word.push(c);
                            }
                        },
                        c => word.push(c),
                    }
                }
            }
            '$' if chars.peek() == Some(&'\'') => {
                chars.next();
                started = true;
                loop {
                    match chars.next().ok_or_else(unterminated)? {
                        '\'' => break,
                        '\\' => word.push(ansi_escape(&mut chars).ok_or_else(unterminated)?),
                        c => word.push(c),
                    }
                }
            }
            '\\' => match chars.next() {
                // A continued line.
                Some('\n') => {}
                Some('\r') => {
                    chars.next_if_eq(&'\n');
                }
                // A continuation pasted into a one-line field.
                Some(' ') if !started => {}
                Some(c) => {
                    started = true;
                    word.push(c);
                }
                None => {}
            },
            c => {
                started = true;
                word.push(c);
            }
        }
    }
    if started {
        out.push(word);
    }
    Ok(out)
}

fn ansi_escape(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<char> {
    let hex = |digits: usize, chars: &mut std::iter::Peekable<std::str::Chars<'_>>| {
        let mut value = 0u32;
        for _ in 0..digits {
            let Some(d) = chars.peek().and_then(|c| c.to_digit(16)) else {
                break;
            };
            chars.next();
            value = value * 16 + d;
        }
        char::from_u32(value)
    };
    Some(match chars.next()? {
        'n' => '\n',
        'r' => '\r',
        't' => '\t',
        'x' => hex(2, chars)?,
        'u' => hex(4, chars)?,
        'U' => hex(8, chars)?,
        c => c,
    })
}

/// Percent-decoding of a form field. `None` if the result is not text that a
/// form row can hold.
fn decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' => {
                let pair = text.get(i + 1..i + 3)?;
                out.push(u8::from_str_radix(pair, 16).ok()?);
                i += 2;
            }
            b => out.push(b),
        }
        i += 1;
    }
    let out = String::from_utf8(out).ok()?;
    (!out.chars().any(char::is_control) && out.trim() == out).then_some(out)
}

fn form_rows(data: &str) -> Option<Vec<KeyValue>> {
    data.split('&')
        .map(|pair| {
            let (name, value) = pair.split_once('=')?;
            let name = decode(name)?;
            // Names are keys of a `.bru` dictionary.
            if name.is_empty() || name.contains(':') || name.starts_with(['~', '@', '"']) {
                return None;
            }
            Some(KeyValue {
                name,
                value: decode(value)?,
                enabled: true,
                description: String::new(),
            })
        })
        .collect()
}

/// The part of `--data-urlencode` that gets sent.
fn url_encode_argument(argument: &str) -> String {
    let encode = |text: &str| {
        text.bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                    (b as char).to_string()
                }
                b' ' => "+".to_string(),
                b => format!("%{b:02X}"),
            })
            .collect::<String>()
    };
    match argument.split_once('=') {
        Some(("", value)) => encode(value),
        Some((name, value)) => format!("{name}={}", encode(value)),
        None => encode(argument),
    }
}

fn part(argument: &str, literal: bool) -> Option<Part> {
    let (name, value) = argument.split_once('=')?;
    let mut part = Part {
        name: name.to_string(),
        value: value.to_string(),
        file: false,
        content_type: None,
    };
    if literal {
        return Some(part);
    }
    if let Some((rest, kind)) = value.rsplit_once(";type=") {
        part.value = rest.to_string();
        part.content_type = Some(kind.to_string());
    }
    if let Some(path) = part.value.strip_prefix('@') {
        part.value = path.to_string();
        part.file = true;
    }
    Some(part)
}

/// Whether `text` looks like a `curl` command.
pub fn is_curl(text: &str) -> bool {
    let text = text.trim_start().trim_start_matches("$ ");
    text.split_whitespace()
        .next()
        .is_some_and(|w| w == "curl" || w == "curl.exe")
}

pub fn parse(command: &str) -> Result<Curl, String> {
    if !is_curl(command) {
        return Err("the text does not start with `curl`".to_string());
    }
    let command = command.trim_start().trim_start_matches("$ ");
    let mut args = words(command)?.into_iter().skip(1).peekable();

    let mut out = Curl::default();
    let mut method = None;
    let mut data: Vec<String> = Vec::new();
    let mut data_file = None;
    let mut parts = Vec::new();
    let mut get = false;
    let mut head = false;
    let mut json = false;
    let mut only_urls = false;

    while let Some(argument) = args.next() {
        if only_urls || !argument.starts_with('-') || argument == "-" {
            if out.url.is_empty() {
                out.url = argument;
            } else {
                out.ignored.push(argument);
            }
            continue;
        }
        if argument == "--" {
            only_urls = true;
            continue;
        }
        // `--name=value` and `-XPOST`.
        let (name, mut inline) = if let Some(long) = argument.strip_prefix("--") {
            match long.split_once('=') {
                Some((n, v)) => (format!("--{n}"), Some(v.to_string())),
                None => (argument.clone(), None),
            }
        } else {
            let mut chars = argument.chars().skip(1);
            match chars.next() {
                Some(c) if SHORT_WITH_VALUE.contains(c) && argument.len() > 2 => {
                    (format!("-{c}"), Some(chars.collect()))
                }
                _ => (argument.clone(), None),
            }
        };
        // Several flags in one, as in `-sSL`.
        if !name.starts_with("--") && name.len() > 2 {
            let mut unknown = false;
            for c in name.chars().skip(1) {
                match c {
                    'G' => get = true,
                    'I' => head = true,
                    c => unknown |= !HARMLESS_FLAGS.contains(&format!("-{c}").as_str()),
                }
            }
            if unknown {
                out.ignored.push(name);
            }
            continue;
        }
        let mut value = || {
            inline
                .take()
                .or_else(|| args.next())
                .ok_or_else(|| format!("`{name}` has no value"))
        };
        match name.as_str() {
            "-X" | "--request" => method = Some(value()?.to_ascii_uppercase()),
            "--url" => out.url = value()?,
            "-H" | "--header" => {
                let header = value()?;
                if let Some((n, v)) = header.split_once(':') {
                    // `Name:` with nothing after it removes a header in curl.
                    if !v.trim().is_empty() {
                        out.headers
                            .push((n.trim().to_string(), v.trim().to_string()));
                    }
                } else if let Some(n) = header.strip_suffix(';') {
                    out.headers.push((n.trim().to_string(), String::new()));
                }
            }
            "-d" | "--data" | "--data-ascii" | "--data-binary" => {
                let v = value()?;
                match v.strip_prefix('@') {
                    Some(path) => data_file = Some(path.to_string()),
                    None => data.push(v),
                }
            }
            "--data-raw" => data.push(value()?),
            "--data-urlencode" => data.push(url_encode_argument(&value()?)),
            "--json" => {
                json = true;
                data.push(value()?);
            }
            "-F" | "--form" => {
                let v = value()?;
                parts.extend(part(&v, false));
            }
            "--form-string" => {
                let v = value()?;
                parts.extend(part(&v, true));
            }
            "-u" | "--user" => {
                let v = value()?;
                let (user, password) = v.split_once(':').unwrap_or((v.as_str(), ""));
                out.basic = Some((user.to_string(), password.to_string()));
            }
            "-b" | "--cookie" => {
                let v = value()?;
                // Without `=` it names a cookie file.
                if v.contains('=') {
                    out.headers.push(("Cookie".to_string(), v));
                }
            }
            "-A" | "--user-agent" => out.headers.push(("User-Agent".to_string(), value()?)),
            "-e" | "--referer" => out.headers.push(("Referer".to_string(), value()?)),
            "-G" | "--get" => get = true,
            "-I" | "--head" => head = true,
            n if SKIPPED_WITH_VALUE.contains(&n) => {
                value()?;
            }
            n if IGNORED_WITH_VALUE.contains(&n) => {
                value()?;
                out.ignored.push(name.clone());
            }
            n if HARMLESS_FLAGS.contains(&n) => {}
            _ => out.ignored.push(name.clone()),
        }
    }

    if out.url.is_empty() {
        return Err("the command has no URL".to_string());
    }

    if get && !data.is_empty() {
        let separator = if out.url.contains('?') { '&' } else { '?' };
        out.url = format!("{}{separator}{}", out.url, data.join("&"));
        data.clear();
    }

    let has_body = !data.is_empty() || data_file.is_some() || !parts.is_empty();
    out.method = method.unwrap_or_else(|| {
        if head {
            "HEAD"
        } else if has_body {
            "POST"
        } else {
            "GET"
        }
        .to_string()
    });

    let content_type = out
        .headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case("content-type"))
        .map(|(_, v)| v.to_ascii_lowercase());
    let drop_content_type = |headers: &mut Vec<(String, String)>, only: &str| {
        headers.retain(|(n, v)| {
            !(n.eq_ignore_ascii_case("content-type") && v.to_ascii_lowercase().starts_with(only))
        })
    };

    if !parts.is_empty() {
        drop_content_type(&mut out.headers, "multipart/form-data");
        out.body = Body::Multipart(parts);
    } else if let Some(path) = data_file {
        out.body = Body::File(path);
    } else if !data.is_empty() {
        let text = data.join("&");
        let kind = content_type.as_deref().unwrap_or_default();
        out.body = if json || kind.contains("json") {
            if json && content_type.is_none() {
                out.headers
                    .push(("Content-Type".to_string(), "application/json".to_string()));
            }
            Body::Json(text)
        } else if kind.contains("xml") {
            Body::Xml(text)
        } else if kind.is_empty() || kind.starts_with("application/x-www-form-urlencoded") {
            match form_rows(&text) {
                Some(rows) => {
                    drop_content_type(&mut out.headers, "application/x-www-form-urlencoded");
                    Body::Form(rows)
                }
                None => {
                    if content_type.is_none() {
                        out.headers.push((
                            "Content-Type".to_string(),
                            "application/x-www-form-urlencoded".to_string(),
                        ));
                    }
                    Body::Text(text)
                }
            }
        } else {
            Body::Text(text)
        };
    }

    Ok(out)
}
