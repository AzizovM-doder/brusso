//! A collection as one HTML page: folders, requests, their documentation and
//! saved examples. The page runs no scripts.

use std::path::Path;

use brusso_bru::{Document, KeyValue, PartValue};
use pulldown_cmark::{CowStr, Event, Options, Parser, Tag};

use crate::collection::{read_document, Collection, Folder, Item, RequestEntry};
use crate::examples;
use crate::protocols;

const MASK: &str = "********";

/// What goes into the page.
#[derive(Debug, Clone, Default)]
pub struct DocsOptions {
    /// Only requests with one of these tags.
    pub tags: Vec<String>,
    /// Without requests with one of these tags.
    pub exclude_tags: Vec<String>,
    /// Environments to list, by name. Secret values are never written.
    pub environments: Vec<String>,
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// An address that cannot run a script.
fn safe_url(url: &str) -> bool {
    let url: String = url
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect::<String>()
        .to_ascii_lowercase();
    match url.split_once(':') {
        // A colon after `/`, `?` or `#` does not make a scheme.
        Some((scheme, _)) if !scheme.contains(['/', '?', '#']) => {
            matches!(scheme, "http" | "https" | "mailto")
        }
        _ => true,
    }
}

/// Markdown as HTML. HTML written in it is shown as text.
fn markdown(text: &str) -> String {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let checked = |url: CowStr<'static>| {
        if safe_url(&url) {
            url
        } else {
            CowStr::Borrowed("#")
        }
    };
    let events = Parser::new_ext(text, options).map(|event| match event {
        Event::Html(html) | Event::InlineHtml(html) => Event::Text(html),
        Event::Start(Tag::Link {
            link_type,
            dest_url,
            title,
            id,
        }) => Event::Start(Tag::Link {
            link_type,
            dest_url: checked(dest_url.into_string().into()),
            title,
            id,
        }),
        Event::Start(Tag::Image {
            link_type,
            dest_url,
            title,
            id,
        }) => Event::Start(Tag::Image {
            link_type,
            dest_url: checked(dest_url.into_string().into()),
            title,
            id,
        }),
        other => other,
    });
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, events);
    html
}

/// A value of a header or parameter that names a credential is shown only when
/// it is a `{{variable}}`.
fn shown(name: &str, value: &str) -> String {
    let name = name.to_ascii_lowercase();
    let credential = [
        "authorization",
        "cookie",
        "token",
        "secret",
        "password",
        "key",
    ]
    .iter()
    .any(|word| name.contains(word));
    if credential && !value.is_empty() && !value.contains("{{") {
        MASK.to_string()
    } else {
        value.to_string()
    }
}

fn table(out: &mut String, title: &str, rows: &[KeyValue]) {
    let rows: Vec<&KeyValue> = rows.iter().filter(|r| r.enabled).collect();
    if rows.is_empty() {
        return;
    }
    out.push_str(&format!("<h5>{title}</h5><table>"));
    for row in rows {
        out.push_str(&format!(
            "<tr><th>{}</th><td>{}</td></tr>",
            escape(&row.name),
            escape(&shown(&row.name, &row.value))
        ));
    }
    out.push_str("</table>");
}

fn code(out: &mut String, title: &str, text: &str) {
    if !text.trim().is_empty() {
        out.push_str(&format!("<h5>{title}</h5><pre>{}</pre>", escape(text)));
    }
}

fn body(out: &mut String, doc: &Document) {
    let mode = doc.body_mode();
    match mode {
        "json" | "text" | "xml" | "sparql" => {
            code(
                out,
                &format!("Body ({mode})"),
                doc.body(mode).unwrap_or_default(),
            );
        }
        "graphql" => {
            code(
                out,
                "Query",
                doc.text_block("body:graphql").unwrap_or_default(),
            );
            code(
                out,
                "Variables",
                doc.text_block("body:graphql:vars").unwrap_or_default(),
            );
        }
        "formUrlEncoded" => table(out, "Form", &doc.key_values("body:form-urlencoded")),
        "multipartForm" => {
            let fields: Vec<KeyValue> = doc
                .multipart_fields()
                .into_iter()
                .map(|field| KeyValue {
                    name: field.name,
                    value: match field.value {
                        PartValue::Text(text) => text,
                        PartValue::Files(paths) => format!("file: {}", paths.join(", ")),
                    },
                    enabled: field.enabled,
                    description: String::new(),
                })
                .collect();
            table(out, "Multipart form", &fields);
        }
        "file" => {
            if let Some((path, _)) = doc.body_file() {
                code(out, "Body file", &path);
            }
        }
        _ => {}
    }
}

struct Page<'a> {
    options: &'a DocsOptions,
    contents: String,
    body: String,
    next: usize,
}

impl Page<'_> {
    fn wanted(&self, path: &Path) -> bool {
        let Ok(doc) = read_document(path) else {
            return false;
        };
        let tags = doc.tags();
        let tagged = |list: &[String]| tags.iter().any(|t| list.contains(t));
        (self.options.tags.is_empty() || tagged(&self.options.tags))
            && !tagged(&self.options.exclude_tags)
    }

    fn any_wanted(&self, items: &[Item]) -> bool {
        items.iter().any(|item| match item {
            Item::Folder(folder) => self.any_wanted(&folder.items),
            // An App is code, not a request to document.
            Item::Request(request) if request.protocol.as_deref() == Some("APP") => false,
            Item::Request(request) => self.wanted(&request.path),
        })
    }

    fn anchor(&mut self) -> String {
        self.next += 1;
        format!("item-{}", self.next)
    }

    fn items(&mut self, items: &[Item], depth: usize, folder_file: &str) {
        self.contents.push_str("<ul>");
        for item in items {
            match item {
                Item::Folder(folder) if self.any_wanted(&folder.items) => {
                    self.folder(folder, depth, folder_file)
                }
                Item::Request(request)
                    if request.protocol.as_deref() != Some("APP") && self.wanted(&request.path) =>
                {
                    self.request(request, depth)
                }
                _ => {}
            }
        }
        self.contents.push_str("</ul>");
    }

    fn folder(&mut self, folder: &Folder, depth: usize, folder_file: &str) {
        let id = self.anchor();
        let level = (depth + 2).min(4);
        let name = escape(&folder.name);
        self.contents
            .push_str(&format!("<li><a href=\"#{id}\">{name}</a>"));
        self.body
            .push_str(&format!("<h{level} id=\"{id}\">{name}</h{level}>"));
        if let Ok(doc) = read_document(&folder.path.join(folder_file)) {
            self.body.push_str(&markdown(doc.docs()));
        }
        self.items(&folder.items, depth + 1, folder_file);
        self.contents.push_str("</li>");
    }

    fn request(&mut self, request: &RequestEntry, depth: usize) {
        let Ok(doc) = read_document(&request.path) else {
            return;
        };
        let id = self.anchor();
        let level = (depth + 2).min(4);
        let name = escape(&request.name);
        let method = escape(
            request
                .method
                .as_deref()
                .or(request.protocol.as_deref())
                .unwrap_or_default(),
        );
        self.contents.push_str(&format!(
            "<li><a href=\"#{id}\"><small>{method}</small> {name}</a></li>"
        ));
        let url = doc
            .url()
            .map(str::to_string)
            .unwrap_or_else(|| protocols::url(&doc).to_string());
        let out = &mut self.body;
        out.push_str(&format!(
            "<section><h{level} id=\"{id}\">{name}</h{level}>\
             <p class=\"url\"><b>{method}</b> <code>{}</code></p>",
            escape(&url)
        ));
        out.push_str(&markdown(doc.docs()));
        table(out, "Query parameters", &doc.query_params());
        table(out, "Path parameters", &doc.path_params());
        table(out, "Headers", &doc.headers());
        let auth = doc.auth_mode();
        if auth != "none" {
            out.push_str(&format!("<p>Auth: <code>{}</code></p>", escape(auth)));
        }
        body(out, &doc);
        for example in examples::list(&request.path).unwrap_or_default() {
            out.push_str(&format!(
                "<details><summary>Example: {} — {} {}</summary><pre>{}</pre></details>",
                escape(&example.name),
                example.status,
                escape(&example.status_text),
                escape(&example.body)
            ));
        }
        out.push_str("</section>");
    }
}

const STYLE: &str = "body{font:14px/1.5 system-ui,sans-serif;margin:0;color:#222;display:flex}\
nav{width:260px;flex:none;border-right:1px solid #ddd;padding:16px;position:sticky;top:0;\
height:100vh;overflow:auto;box-sizing:border-box}nav ul{list-style:none;padding-left:12px;margin:4px 0}\
nav a{color:inherit;text-decoration:none}nav small{color:#777}main{padding:24px 32px;max-width:860px;\
min-width:0}section{border-top:1px solid #eee;padding:8px 0 16px}table{border-collapse:collapse}\
td,th{border:1px solid #ddd;padding:4px 10px;text-align:left}pre{background:#f6f6f6;padding:10px;\
overflow:auto;max-height:360px}code{background:#f6f6f6;padding:1px 4px;word-break:break-all}\
img{max-width:100%}@media(max-width:700px){body{display:block}nav{position:static;width:auto;height:auto}}";

/// `<name>.html`, with characters that a file name cannot hold replaced.
pub fn file_name(name: &str) -> String {
    let name: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    let name = name.trim().trim_start_matches('.');
    let name = if name.is_empty() { "collection" } else { name };
    format!("{name}-docs.html")
}

/// The documentation page of `collection`.
pub fn html(collection: &Collection, options: &DocsOptions) -> String {
    let format = collection.format;
    let mut page = Page {
        options,
        contents: String::new(),
        body: String::new(),
        next: 0,
    };
    let name = escape(&collection.name);
    page.body.push_str(&format!("<h1>{name}</h1>"));
    if let Ok(doc) = read_document(&collection.root.join(format.collection_file())) {
        page.body.push_str(&markdown(doc.docs()));
    }
    for wanted in &options.environments {
        let Some(found) = collection.environments.iter().find(|e| &e.name == wanted) else {
            continue;
        };
        let environment = &found.environment;
        page.body
            .push_str(&format!("<h3>Environment: {}</h3>", escape(&found.name)));
        table(&mut page.body, "Variables", &environment.variables);
        let secrets: Vec<String> = environment
            .secrets
            .iter()
            .filter(|s| s.enabled)
            .map(|s| format!("<code>{}</code>", escape(&s.name)))
            .collect();
        if !secrets.is_empty() {
            page.body
                .push_str(&format!("<p>Secret variables: {}</p>", secrets.join(", ")));
        }
    }
    page.items(&collection.items, 0, format.folder_file());
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; \
         style-src 'unsafe-inline'; img-src http: https: data:\">\
         <title>{name}</title><style>{STYLE}</style></head>\n<body><nav>{}</nav>\n\
         <main>{}</main></body></html>\n",
        page.contents, page.body
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_cannot_bring_in_scripts() {
        let html = markdown(
            "# T\n<script>alert(1)</script>\n\n[a](javascript:alert(1)) \
             [b](JaVaScRiPt:x) [c](https://example.com/x) ![d](data:x)\n",
        );
        assert!(!html.contains("<script"), "{html}");
        assert!(!html.to_ascii_lowercase().contains("javascript:"), "{html}");
        assert!(html.contains("href=\"https://example.com/x\""), "{html}");
        assert!(html.contains("src=\"#\""), "{html}");
    }

    #[test]
    fn writes_a_page_without_credentials() {
        let root = std::env::temp_dir().join(format!("brusso-docs-{}", std::process::id()));
        std::fs::create_dir_all(root.join("users")).unwrap();
        std::fs::create_dir_all(root.join("environments")).unwrap();
        let write = |name: &str, text: &str| std::fs::write(root.join(name), text).unwrap();
        write("bruno.json", r#"{"name":"Demo <API>","version":"1"}"#);
        write("collection.bru", "docs {\n  Welcome **here**.\n}\n");
        write(
            "environments/local.bru",
            "vars {\n  url: http://x\n}\nvars:secret [\n  token\n]\n",
        );
        write(
            "users/list.bru",
            "meta {\n  name: List users\n}\n\nget {\n  url: {{url}}/users\n  auth: bearer\n}\n\n\
             headers {\n  Authorization: Bearer hard-coded\n  X-Api-Key: {{token}}\n  \
             Accept: <json>\n}\n\nauth:bearer {\n  token: also-hard-coded\n}\n\n\
             docs {\n  Lists <b>everyone</b>.\n}\n",
        );
        write(
            "hidden.bru",
            "meta {\n  name: Hidden one\n  tags: [\n    wip\n  ]\n}\n\nget {\n  url: x\n}\n",
        );
        let collection = Collection::open(&root).unwrap();
        let page = html(
            &collection,
            &DocsOptions {
                exclude_tags: vec!["wip".into()],
                environments: vec!["local".into()],
                ..DocsOptions::default()
            },
        );
        std::fs::remove_dir_all(&root).unwrap();
        for expected in [
            "<h1>Demo &lt;API&gt;</h1>",
            "Welcome <strong>here</strong>.",
            "List users",
            "{{url}}/users",
            "{{token}}",
            "&lt;json&gt;",
            "Lists &lt;b&gt;everyone&lt;/b&gt;",
            "Secret variables: <code>token</code>",
        ] {
            assert!(page.contains(expected), "{expected}: {page}");
        }
        assert!(!page.contains("hard-coded"), "{page}");
        assert!(!page.contains("Hidden one"), "{page}");
    }
}
