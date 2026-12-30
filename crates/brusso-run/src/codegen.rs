//! A request as code: what Brusso would send, written for other tools.

use brusso_http::{Auth, Body, Part, PartData, Request};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    Curl,
    Fetch,
    Axios,
    Python,
    Go,
}

impl Language {
    pub const ALL: [Language; 5] = [
        Language::Curl,
        Language::Fetch,
        Language::Axios,
        Language::Python,
        Language::Go,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Language::Curl => "cURL",
            Language::Fetch => "JavaScript (fetch)",
            Language::Axios => "JavaScript (axios)",
            Language::Python => "Python (requests)",
            Language::Go => "Go (net/http)",
        }
    }

    /// The syntax highlighting that fits.
    pub fn syntax(self) -> &'static str {
        match self {
            Language::Curl => "bash",
            Language::Fetch | Language::Axios => "javascript",
            Language::Python => "python",
            Language::Go => "go",
        }
    }
}

/// A string literal that JavaScript, Python and Go all read the same.
fn quoted(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// One word for a POSIX shell.
fn shell(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn text_of(bytes: &[u8]) -> Option<&str> {
    std::str::from_utf8(bytes).ok()
}

/// Headers with one entry per name, for the languages that take a map.
fn merged(headers: &[(String, String)]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (name, value) in headers {
        match out.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
            Some((_, all)) => {
                all.push_str(", ");
                all.push_str(value);
            }
            None => out.push((name.clone(), value.clone())),
        }
    }
    out
}

/// What the code cannot do by itself, as comment lines.
fn notes(request: &Request, language: Language) -> Vec<String> {
    let mut notes = Vec::new();
    let scheme = match &request.auth {
        Some(Auth::Digest(_)) => Some("Digest"),
        Some(Auth::Ntlm(_)) => Some("NTLM"),
        Some(Auth::AwsV4(_)) => Some("AWS Signature v4"),
        Some(Auth::OAuth1(_)) => Some("OAuth 1.0 signing"),
        Some(Auth::OAuth2(_)) => Some("the OAuth 2.0 token"),
        Some(Auth::EdgeGrid(_)) => Some("Akamai EdgeGrid signing"),
        None => None,
    };
    // curl does Digest itself.
    let digest = matches!(request.auth, Some(Auth::Digest(_)));
    if let Some(scheme) = scheme.filter(|_| !(digest && language == Language::Curl)) {
        notes.push(format!(
            "{scheme} is added by Brusso while sending; this code leaves it out."
        ));
    }
    if matches!(&request.body, Some(Body::Bytes(b)) if text_of(b).is_none()) {
        notes.push("The binary body is left out.".to_string());
    }
    notes
}

/// The headers to write. `multipart/form-data` is set by the form itself.
fn headers_of(request: &Request) -> Vec<(String, String)> {
    request
        .headers
        .iter()
        .filter(|(name, _)| {
            !(matches!(request.body, Some(Body::Multipart { .. }))
                && name.eq_ignore_ascii_case("content-type"))
        })
        .cloned()
        .collect()
}

pub fn generate(request: &Request, language: Language) -> String {
    let comment = match language {
        Language::Curl | Language::Python => "#",
        _ => "//",
    };
    let mut out: String = notes(request, language)
        .into_iter()
        .map(|note| format!("{comment} {note}\n"))
        .collect();
    out.push_str(&match language {
        Language::Curl => curl(request),
        Language::Fetch => fetch(request),
        Language::Axios => axios(request),
        Language::Python => python(request),
        Language::Go => go(request),
    });
    out
}

fn curl(request: &Request) -> String {
    let mut lines = vec![format!("curl {}", shell(&request.url))];
    let method = request.method.as_str();
    let has_body = request.body.is_some();
    // curl picks GET, or POST when there is a body.
    if method == "HEAD" {
        lines.push("--head".to_string());
    } else if method != if has_body { "POST" } else { "GET" } {
        lines.push(format!("--request {}", shell(method)));
    }
    if request.options.follow_redirects {
        lines.push("--location".to_string());
    }
    if let Some(Auth::Digest(auth)) = &request.auth {
        lines.push(format!(
            "--digest --user {}",
            shell(&format!("{}:{}", auth.username, auth.password))
        ));
    }
    for (name, value) in headers_of(request) {
        // `Name;` sends an empty header; `Name:` would remove it.
        lines.push(if value.is_empty() {
            format!("--header {}", shell(&format!("{name};")))
        } else {
            format!("--header {}", shell(&format!("{name}: {value}")))
        });
    }
    match &request.body {
        None => {}
        Some(Body::Bytes(bytes)) => {
            if let Some(text) = text_of(bytes) {
                lines.push(format!("--data-raw {}", shell(text)));
            }
        }
        Some(Body::File(path)) => {
            lines.push(format!(
                "--data-binary {}",
                shell(&format!("@{}", path.display()))
            ));
        }
        Some(Body::Multipart { parts, .. }) => {
            for Part {
                name,
                content_type,
                data,
            } in parts
            {
                match data {
                    PartData::Text(text) => {
                        lines.push(format!(
                            "--form-string {}",
                            shell(&format!("{name}={text}"))
                        ));
                    }
                    PartData::File(path) => {
                        let mut value = format!("{name}=@\"{}\"", path.display());
                        if let Some(content_type) = content_type {
                            value.push_str(&format!(";type={content_type}"));
                        }
                        lines.push(format!("--form {}", shell(&value)));
                    }
                }
            }
        }
    }
    lines.join(" \\\n  ") + "\n"
}

/// The setup and the body expression of the two JavaScript forms.
fn javascript_body(request: &Request) -> (String, Option<String>) {
    match &request.body {
        None => (String::new(), None),
        Some(Body::Bytes(bytes)) => (String::new(), text_of(bytes).map(quoted)),
        Some(Body::File(path)) => (
            format!(
                "import {{ readFile }} from \"node:fs/promises\";\n\nconst body = await readFile({});\n",
                quoted(&path.display().to_string())
            ),
            Some("body".to_string()),
        ),
        Some(Body::Multipart { parts, .. }) => {
            let mut setup = String::new();
            if parts.iter().any(|p| matches!(p.data, PartData::File(_))) {
                setup.push_str("import { openAsBlob } from \"node:fs\";\n\n");
            }
            setup.push_str("const form = new FormData();\n");
            for part in parts {
                let name = quoted(&part.name);
                match &part.data {
                    PartData::Text(text) => {
                        setup.push_str(&format!("form.append({name}, {});\n", quoted(text)))
                    }
                    PartData::File(path) => {
                        let file = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let options = part
                            .content_type
                            .as_ref()
                            .map(|t| format!(", {{ type: {} }}", quoted(t)))
                            .unwrap_or_default();
                        setup.push_str(&format!(
                            "form.append({name}, await openAsBlob({}{options}), {});\n",
                            quoted(&path.display().to_string()),
                            quoted(&file)
                        ));
                    }
                }
            }
            (setup, Some("form".to_string()))
        }
    }
}

fn javascript_headers(headers: &[(String, String)], indent: &str) -> String {
    let lines: String = merged(headers)
        .iter()
        .map(|(n, v)| format!("{indent}  {}: {},\n", quoted(n), quoted(v)))
        .collect();
    format!("{{\n{lines}{indent}}}")
}

fn fetch(request: &Request) -> String {
    let (setup, body) = javascript_body(request);
    let mut out = setup;
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(&format!(
        "const response = await fetch({}, {{\n  method: {},\n",
        quoted(&request.url),
        quoted(&request.method)
    ));
    let headers = headers_of(request);
    if !headers.is_empty() {
        out.push_str(&format!(
            "  headers: {},\n",
            javascript_headers(&headers, "  ")
        ));
    }
    if let Some(body) = body {
        out.push_str(&format!("  body: {body},\n"));
    }
    if !request.options.follow_redirects {
        out.push_str("  redirect: \"manual\",\n");
    }
    out.push_str("});\n\nconsole.log(response.status, await response.text());\n");
    out
}

fn axios(request: &Request) -> String {
    let (setup, body) = javascript_body(request);
    let mut out = String::from("import axios from \"axios\";\n");
    out.push_str(&setup);
    out.push_str(&format!(
        "\nconst response = await axios({{\n  method: {},\n  url: {},\n",
        quoted(&request.method),
        quoted(&request.url)
    ));
    let headers = headers_of(request);
    if !headers.is_empty() {
        out.push_str(&format!(
            "  headers: {},\n",
            javascript_headers(&headers, "  ")
        ));
    }
    if let Some(body) = body {
        out.push_str(&format!("  data: {body},\n"));
    }
    if !request.options.follow_redirects {
        out.push_str("  maxRedirects: 0,\n");
    }
    out.push_str("});\n\nconsole.log(response.status, response.data);\n");
    out
}

fn python(request: &Request) -> String {
    let mut out = String::from("import requests\n\n");
    let headers = headers_of(request);
    let mut arguments = vec![quoted(&request.method), quoted(&request.url)];
    if !headers.is_empty() {
        out.push_str("headers = {\n");
        for (name, value) in merged(&headers) {
            out.push_str(&format!("    {}: {},\n", quoted(&name), quoted(&value)));
        }
        out.push_str("}\n");
        arguments.push("headers=headers".to_string());
    }
    match &request.body {
        None => {}
        Some(Body::Bytes(bytes)) => {
            if let Some(text) = text_of(bytes) {
                out.push_str(&format!("data = {}.encode()\n", quoted(text)));
                arguments.push("data=data".to_string());
            }
        }
        Some(Body::File(path)) => {
            out.push_str(&format!(
                "data = open({}, \"rb\")\n",
                quoted(&path.display().to_string())
            ));
            arguments.push("data=data".to_string());
        }
        Some(Body::Multipart { parts, .. }) => {
            out.push_str("files = [\n");
            for part in parts {
                let value = match &part.data {
                    PartData::Text(text) => format!("(None, {})", quoted(text)),
                    PartData::File(path) => {
                        let file = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let content_type = part
                            .content_type
                            .as_ref()
                            .map(|t| format!(", {}", quoted(t)))
                            .unwrap_or_default();
                        format!(
                            "({}, open({}, \"rb\"){content_type})",
                            quoted(&file),
                            quoted(&path.display().to_string())
                        )
                    }
                };
                out.push_str(&format!("    ({}, {value}),\n", quoted(&part.name)));
            }
            out.push_str("]\n");
            arguments.push("files=files".to_string());
        }
    }
    if !request.options.follow_redirects {
        arguments.push("allow_redirects=False".to_string());
    }
    out.push_str(&format!(
        "\nresponse = requests.request({})\nprint(response.status_code, response.text)\n",
        arguments.join(", ")
    ));
    out
}

fn go(request: &Request) -> String {
    let mut imports = vec!["fmt", "io", "net/http"];
    let mut setup = String::new();
    let mut body = "nil";
    let mut content_type = None;
    match &request.body {
        None => {}
        Some(Body::Bytes(bytes)) => {
            if let Some(text) = text_of(bytes) {
                imports.push("strings");
                setup.push_str(&format!("\tbody := strings.NewReader({})\n", quoted(text)));
                body = "body";
            }
        }
        Some(Body::File(path)) => {
            imports.push("os");
            setup.push_str(&format!(
                "\tbody, err := os.Open({})\n\tif err != nil {{\n\t\tpanic(err)\n\t}}\n\tdefer body.Close()\n",
                quoted(&path.display().to_string())
            ));
            body = "body";
        }
        Some(Body::Multipart { parts, .. }) => {
            imports.extend(["bytes", "mime/multipart"]);
            setup.push_str("\tbody := &bytes.Buffer{}\n\tform := multipart.NewWriter(body)\n");
            for (index, part) in parts.iter().enumerate() {
                let name = quoted(&part.name);
                match &part.data {
                    PartData::Text(text) => {
                        setup.push_str(&format!("\tform.WriteField({name}, {})\n", quoted(text)))
                    }
                    PartData::File(path) => {
                        if !imports.contains(&"os") {
                            imports.push("os");
                        }
                        let file = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        setup.push_str(&format!(
                            "\tfile{index}, err := os.Open({})\n\tif err != nil {{\n\t\tpanic(err)\n\t}}\n\
                             \tdefer file{index}.Close()\n\
                             \tpart{index}, _ := form.CreateFormFile({name}, {})\n\
                             \tio.Copy(part{index}, file{index})\n",
                            quoted(&path.display().to_string()),
                            quoted(&file)
                        ));
                    }
                }
            }
            setup.push_str("\tform.Close()\n");
            body = "body";
            content_type = Some("form.FormDataContentType()");
        }
    }
    imports.sort_unstable();
    let imports: String = imports.iter().map(|i| format!("\t\"{i}\"\n")).collect();
    let mut headers: String = headers_of(request)
        .iter()
        .map(|(n, v)| format!("\trequest.Header.Add({}, {})\n", quoted(n), quoted(v)))
        .collect();
    if let Some(content_type) = content_type {
        headers.push_str(&format!(
            "\trequest.Header.Set(\"Content-Type\", {content_type})\n"
        ));
    }
    format!(
        "package main\n\nimport (\n{imports})\n\nfunc main() {{\n{setup}\
         \trequest, err := http.NewRequest({}, {}, {body})\n\
         \tif err != nil {{\n\t\tpanic(err)\n\t}}\n{headers}\
         \tresponse, err := http.DefaultClient.Do(request)\n\
         \tif err != nil {{\n\t\tpanic(err)\n\t}}\n\tdefer response.Body.Close()\n\
         \ttext, _ := io.ReadAll(response.Body)\n\tfmt.Println(response.Status, string(text))\n}}\n",
        quoted(&request.method),
        quoted(&request.url)
    )
}
