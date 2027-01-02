//! OpenCollection YAML. The files in `fixtures/yml` come in pairs written by
//! Bruno's own library (`@usebruno/filestore` 0.15.0) from the same request,
//! so both must read the same.

use std::path::PathBuf;

use brusso_bru::{Document, Environment, Item, KeyValue, MultipartField};
use brusso_run::{draft, yml};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/yml")
}

fn text(name: &str) -> String {
    std::fs::read_to_string(fixtures().join(name)).unwrap()
}

fn bru(name: &str) -> Document {
    brusso_bru::parse(&text(name)).unwrap()
}

/// Everything a request is made of, as text that is easy to compare.
fn view(doc: &Document) -> Vec<String> {
    let enabled = |pairs: Vec<KeyValue>| {
        pairs
            .into_iter()
            .map(|p| format!("{}={} {}", p.name, p.value, p.enabled))
            .collect::<Vec<_>>()
    };
    let mut out = Vec::new();
    let mut add = |label: &str, value: String| {
        if !value.is_empty() {
            out.push(format!("{label}: {value}"));
        }
    };
    add("name", doc.name().unwrap_or_default().into());
    add("seq", doc.get("meta", "seq").unwrap_or_default().into());
    add("method", doc.method().unwrap_or_default());
    add("url", doc.url().unwrap_or_default().into());
    add("headers", enabled(doc.headers()).join("; "));
    add("query", enabled(doc.query_params()).join("; "));
    add("path", enabled(doc.path_params()).join("; "));
    let mode = doc.body_mode();
    add("body mode", mode.into());
    add("body", doc.body(mode).unwrap_or_default().into());
    // Only the selected body is stored in YAML.
    match mode {
        "formUrlEncoded" => add(
            "form",
            enabled(doc.key_values("body:form-urlencoded")).join("; "),
        ),
        "multipartForm" => add("parts", format!("{:?}", doc.multipart_fields())),
        "file" => {
            let files: Vec<MultipartField> =
                doc.entries("body:file").iter().map(Into::into).collect();
            add("files", format!("{files:?}"));
        }
        _ => {}
    }
    add(
        "graphql",
        doc.text_block("body:graphql").unwrap_or_default().into(),
    );
    add(
        "graphql vars",
        doc.text_block("body:graphql:vars")
            .unwrap_or_default()
            .into(),
    );
    add("auth mode", doc.auth_mode().into());
    add(
        "settings auth",
        doc.get("auth", "mode").unwrap_or_default().into(),
    );
    let mut blocks: Vec<&str> = doc
        .nodes
        .iter()
        .filter_map(|node| match &node.item {
            Item::Block(b) if b.name.starts_with("auth:") => Some(b.name.as_str()),
            _ => None,
        })
        .collect();
    blocks.sort_unstable();
    for block in blocks {
        let mut pairs = enabled(doc.key_values(block));
        // Bruno spells out these defaults in YAML only.
        pairs.retain(|p| {
            !p.contains("= ")
                && !p.starts_with("auto_refresh_token=false")
                && !p.starts_with("token_source=access_token")
        });
        pairs.sort();
        add(block, pairs.join("; "));
    }
    add("vars", enabled(doc.request_vars()).join("; "));
    add(
        "response vars",
        enabled(doc.key_values("vars:post-response")).join("; "),
    );
    add("assert", enabled(doc.assertions()).join("; "));
    add("pre", doc.pre_request_script().into());
    add("post", doc.post_response_script().into());
    add("tests", doc.tests().into());
    let settings = doc.settings();
    add(
        "timeout",
        format!("{:?}", settings.timeout_ms.filter(|t| *t > 0)),
    );
    add("docs", doc.docs().into());
    out
}

fn request_names() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(fixtures())
        .unwrap()
        .filter_map(|e| {
            let path = e.unwrap().path();
            let stem = path.file_stem()?.to_str()?.to_string();
            let is_yml = path.extension()? == "yml";
            (is_yml && !matches!(stem.as_str(), "env" | "folder" | "opencollection"))
                .then_some(stem)
        })
        .collect();
    names.sort();
    names
}

#[test]
fn yaml_reads_like_bru() {
    let names = request_names();
    assert!(names.len() > 20, "{names:?}");
    for name in names {
        let from_yml = yml::read(&text(&format!("{name}.yml"))).unwrap();
        let from_bru = bru(&format!("{name}.bru"));
        assert_eq!(view(&from_yml), view(&from_bru), "{name}");
    }
}

#[test]
fn settings_files_and_environments_read_like_bru() {
    for (yaml, plain) in [
        ("opencollection.yml", "collection.bru"),
        ("folder.yml", "folder.bru"),
    ] {
        let from_yml = yml::read(&text(yaml)).unwrap();
        assert_eq!(view(&from_yml), view(&bru(plain)), "{yaml}");
    }
    let from_yml = Environment::from(&yml::read(&text("env.yml")).unwrap());
    assert_eq!(from_yml, Environment::from(&bru("env.bru")));
}

#[test]
fn an_untouched_file_is_returned_as_it_is() {
    for name in request_names() {
        let source = text(&format!("{name}.yml"));
        let doc = yml::read(&source).unwrap();
        assert_eq!(yml::write(&doc, &source).unwrap(), source, "{name}");
    }
}

/// A file Bruno wrote keeps its layout: one edit changes one line.
#[test]
fn an_edit_changes_only_its_line() {
    let mut names = request_names();
    names.retain(|n| n != "custom-method");
    for name in names {
        let source = text(&format!("{name}.yml"));
        let mut doc = yml::read(&source).unwrap();
        draft::set_field(&mut doc, "meta", "name", "changed");
        let written = yml::write(&doc, &source).unwrap();
        let old: Vec<&str> = source.lines().collect();
        let new: Vec<&str> = written.lines().collect();
        assert_eq!(old.len(), new.len(), "{name}:\n{written}");
        let changed: Vec<&&str> = new
            .iter()
            .zip(&old)
            .filter(|(a, b)| a != b)
            .map(|p| p.0)
            .collect();
        assert_eq!(changed, [&"  name: changed"], "{name}");
    }
}

/// Writing a whole request into a new file gives the same request back.
#[test]
fn a_request_written_from_scratch_reads_back() {
    let empty = "info:\n  name: x\n  type: http\n";
    for name in request_names() {
        let doc = bru(&format!("{name}.bru"));
        let written = yml::write(&doc, empty).unwrap_or_else(|e| panic!("{name}: {e}"));
        let read = yml::read(&written).unwrap();
        let mut expected = view(&doc);
        // YAML has no mark for a request-local variable.
        for line in &mut expected {
            if line.starts_with("vars: ") {
                *line = line.replace('@', "");
            }
        }
        assert_eq!(view(&read), expected, "{name}:\n{written}");
        if let Ok(dir) = std::env::var("BRUSSO_YML_OUT") {
            std::fs::write(PathBuf::from(dir).join(format!("{name}.yml")), written).unwrap();
        }
    }
}

#[test]
fn what_brusso_does_not_model_survives_an_edit() {
    let source = "\
info:
  name: a
  type: http

http:
  method: GET
  url: http://x
  headers:
    - name: a
      value: \"1\"
      description: kept
  params:
    - name: q
      value: \"2\"
      type: query
      description: also kept

runtime:
  variables:
    - name: n
      value:
        type: number
        data: \"5\"
  actions:
    - type: something-new
      data: 1

examples:
  - name: example
    request:
      url: http://y

docs: hello
";
    let mut doc = yml::read(source).unwrap();
    let headers = [
        KeyValue {
            name: "a".into(),
            value: "changed".into(),
            enabled: false,
            description: String::new(),
        },
        KeyValue {
            name: "b".into(),
            value: "true".into(),
            enabled: true,
            description: String::new(),
        },
    ];
    draft::set_rows(&mut doc, "headers", &headers);
    let written = yml::write(&doc, source).unwrap();
    for kept in [
        "description: kept",
        "description: also kept",
        "type: number",
        "type: something-new",
        "examples:",
        "url: http://y",
        "docs: hello",
        "value: changed",
        "disabled: true",
        "value: \"true\"",
    ] {
        assert!(written.contains(kept), "{kept}:\n{written}");
    }
}

#[test]
fn awkward_text_reads_back() {
    let empty = "info:\n  name: x\n  type: http\n";
    for value in [
        "",
        " ",
        "a: b",
        "a #b",
        "#a",
        "- a",
        "[1]",
        "{a}",
        "true",
        "null",
        "1",
        "01",
        "1e3",
        "yes",
        "~",
        "'",
        "\"",
        "a\\b",
        "a\tb",
        "&x",
        "*x",
        "!x",
        "%x",
        "@x",
        "`x",
        "|",
        ">",
        "x:",
        "?",
        ",",
        "Тоҷикӣ ✓",
        "a\u{7f}b",
        "a\u{2028}b",
    ] {
        let mut doc = yml::read(empty).unwrap();
        draft::set_method(&mut doc, "GET");
        draft::set_url(&mut doc, value);
        draft::set_body_mode(&mut doc, "text");
        for body in [
            value.to_string(),
            format!("{value}\nsecond"),
            format!("first\n{value}"),
            format!("first\n  {value}\n"),
            format!("first\n\n\n{value}\n\n"),
            "  indented first\nline".to_string(),
        ] {
            draft::set_body(&mut doc, "text", &body);
            let written = yml::write(&doc, empty).unwrap_or_else(|e| panic!("{body:?}: {e}"));
            let read = yml::read(&written).unwrap();
            assert_eq!(read.body("text").unwrap_or_default(), body, "{written}");
            assert_eq!(read.url().unwrap_or_default(), value.trim(), "{written}");
        }
    }
}

#[test]
fn settings_files_and_environments_written_from_scratch_read_back() {
    for (empty, plain, name) in [
        (
            "opencollection: 1.0.0\n",
            "collection.bru",
            "opencollection.yml",
        ),
        ("info:\n  type: folder\n", "folder.bru", "folder.yml"),
        ("name: dev\n", "env.bru", "env.yml"),
    ] {
        let doc = bru(plain);
        let written = yml::write(&doc, empty).unwrap_or_else(|e| panic!("{name}: {e}"));
        let read = yml::read(&written).unwrap();
        assert_eq!(view(&read), view(&doc), "{written}");
        assert_eq!(
            Environment::from(&read),
            Environment::from(&doc),
            "{written}"
        );
        if let Ok(dir) = std::env::var("BRUSSO_YML_OUT") {
            std::fs::write(PathBuf::from(dir).join(name), written).unwrap();
        }
    }
}
