//! The files in `fixtures/` were written by Bruno's own serializer
//! (`@usebruno/lang` 0.42.0).

use brusso_bru::{parse, Content, Document, Entry, Environment, Item, Value};

const FIXTURES: &[(&str, &str)] = &[
    ("get-users", include_str!("fixtures/get-users.bru")),
    ("create-user", include_str!("fixtures/create-user.bru")),
    ("multiline-url", include_str!("fixtures/multiline-url.bru")),
    ("custom-method", include_str!("fixtures/custom-method.bru")),
    ("environment", include_str!("fixtures/environment.bru")),
];

fn fixture(name: &str) -> Document {
    let (_, source) = FIXTURES.iter().find(|(n, _)| *n == name).unwrap();
    parse(source).unwrap()
}

fn pairs(values: &[brusso_bru::KeyValue]) -> Vec<(&str, &str, bool)> {
    values
        .iter()
        .map(|v| (v.name.as_str(), v.value.as_str(), v.enabled))
        .collect()
}

#[test]
fn bruno_files_are_written_back_byte_for_byte() {
    for (name, source) in FIXTURES {
        let written = parse(source).unwrap().to_bru().unwrap();
        assert_eq!(&written, source, "fixture {name}");
    }
}

#[test]
fn crlf_files_keep_their_line_endings() {
    for (name, source) in FIXTURES {
        let source = source.replace('\n', "\r\n");
        let written = parse(&source).unwrap().to_bru().unwrap();
        assert_eq!(written, source, "fixture {name}");
    }
}

#[test]
fn reads_a_request() {
    let doc = fixture("get-users");
    assert_eq!(doc.name(), Some("Get users"));
    assert_eq!(doc.method().as_deref(), Some("GET"));
    assert_eq!(doc.url(), Some("{{baseUrl}}/users/:id?limit=10"));
    assert_eq!(doc.body_mode(), "none");
    assert_eq!(doc.auth_mode(), "bearer");
    assert_eq!(doc.get("auth:bearer", "token"), Some("{{token}}"));
    assert_eq!(
        pairs(&doc.query_params()),
        [("limit", "10", true), ("debug", "true", false)]
    );
    assert_eq!(pairs(&doc.path_params()), [("id", "42", true)]);
    assert_eq!(
        pairs(&doc.headers()),
        [
            ("accept", "application/json", true),
            ("x key: \"odd\" {name}", "v", true),
            ("x-empty", "", true),
            ("x-off", "no", false),
        ]
    );
    assert_eq!(
        pairs(&doc.request_vars()),
        [("limit", "10", true), ("scratch", "1", true)]
    );
    assert_eq!(
        doc.entries("headers")[0].annotations,
        ["@description('Wanted format')"]
    );
    assert_eq!(
        doc.entries("meta")[3].value,
        Value::List(vec!["smoke".into(), "users".into()])
    );
}

#[test]
fn reads_bodies_scripts_and_multiline_values() {
    let doc = fixture("create-user");
    assert_eq!(doc.body_mode(), "json");
    assert_eq!(
        doc.body("json"),
        Some("{\n  \"name\": \"Али\",\n  \"nested\": {\n    \"a\": [1, 2]\n  }\n}\n\n}")
    );
    assert_eq!(doc.headers()[1].value, "first\nsecond");
    assert_eq!(
        doc.entries("headers")[1].annotations,
        ["@description('''\n  two\n  lines\n''')"]
    );
    assert_eq!(
        doc.text_block("script:pre-request"),
        Some("req.setHeader(\"x\", \"1\");\n\nif (true) {\n}")
    );
    assert_eq!(
        doc.text_block("docs"),
        Some("# Create user\n\n}\nCreates a user.")
    );
}

#[test]
fn reads_multiline_url_custom_method_and_content_type() {
    assert_eq!(
        fixture("multiline-url").url(),
        Some("https://example.com/a\n?b=1")
    );

    let doc = fixture("custom-method");
    assert_eq!(doc.method().as_deref(), Some("PURGE"));
    let parts = doc.entries("body:multipart-form");
    assert_eq!(parts[0].text(), "line one\nline two");
    assert_eq!(
        parts[0].trailing.as_deref(),
        Some("@contentType(text/plain)")
    );
    assert_eq!(parts[1].text(), "@file(a.png|b.png)");
}

#[test]
fn reads_an_environment() {
    let env = Environment::from(&fixture("environment"));
    assert_eq!(
        pairs(&env.variables),
        [
            ("baseUrl", "http://localhost:3000", true),
            ("pem", "-----BEGIN-----\nabc\n-----END-----", true),
            ("old", "x", false),
        ]
    );
    assert_eq!(
        pairs(&env.secrets),
        [("token", "", true), ("password", "", false)]
    );
}

#[test]
fn reads_the_older_query_and_body_blocks() {
    let doc = parse(
        "post {\n  url: http://a\n  body: json\n}\n\nquery {\n  a: 1\n}\n\nbody {\n  {}\n}\n",
    )
    .unwrap();
    assert_eq!(pairs(&doc.query_params()), [("a", "1", true)]);
    assert_eq!(doc.body("json"), Some("{}"));
}

#[test]
fn keeps_unknown_blocks_verbatim() {
    let source = "something:new {\n  a: b\n    { not parsed }\n}\n";
    let doc = parse(source).unwrap();
    assert_eq!(
        doc.text_block("something:new"),
        Some("a: b\n  { not parsed }")
    );
    assert_eq!(doc.to_bru().unwrap(), source);
}

#[test]
fn accepts_hand_written_spacing() {
    let doc = parse("\u{feff}meta{\n    name:   Spaced  \n\n}\nheaders {}\n\n\nbody:json {\n\n}\n")
        .unwrap();
    assert_eq!(doc.name(), Some("Spaced"));
    assert!(doc.headers().is_empty());
    assert_eq!(doc.body("json"), Some(""));
    // Re-reading the normalised output gives the same content.
    let again = parse(&doc.to_bru().unwrap()).unwrap();
    assert_eq!(again, doc);
}

#[test]
fn edits_survive_a_round_trip() {
    let mut doc = fixture("get-users");
    for node in &mut doc.nodes {
        if let Item::Block(block) = &mut node.item {
            if let (true, Content::Dict(entries)) = (block.name == "headers", &mut block.content) {
                entries.push(Entry::new("x new: key", "multi\n  indented\n\nend"));
            }
        }
    }
    let again = parse(&doc.to_bru().unwrap()).unwrap();
    let added = again.entries("headers").last().unwrap();
    assert_eq!(added.key, "x new: key");
    assert_eq!(added.value, Value::Text("multi\n  indented\n\nend".into()));
}

#[test]
fn refuses_to_write_values_that_would_corrupt_the_file() {
    for value in ["a\n'''\nb", "'''"] {
        let mut doc = parse("vars {\n  a: 1\n}\n").unwrap();
        if let Item::Block(block) = &mut doc.nodes[0].item {
            if let Content::Dict(entries) = &mut block.content {
                entries[0].value = Value::Text(value.into());
            }
        }
        assert_eq!(doc.to_bru().unwrap_err().key, "a");
    }
}

#[test]
fn reports_where_parsing_failed() {
    for (source, line) in [
        ("get {\n  url: a\n", 1),
        ("meta {\n  name\n}\n", 2),
        ("nonsense\n", 1),
        ("vars {\n  a: '''\n    x\n", 2),
        ("vars {\n  @description('x')\n}\n", 3),
    ] {
        assert_eq!(parse(source).unwrap_err().line, line, "{source:?}");
    }
}

#[test]
fn a_lone_bracket_is_a_value_unless_a_word_list_follows() {
    let source = "params:path {\n  a: [\n  b: '''\n    ]\n    x\n  '''\n}\n";
    let doc = parse(source).unwrap();
    assert_eq!(pairs(&doc.path_params())[0], ("a", "[", true));
    assert_eq!(doc.to_bru().unwrap(), source);
}

#[test]
fn a_key_ending_in_a_backslash_is_not_quoted() {
    let source = "params:query {\n  \"k\\: v\n}\n";
    let doc = parse(source).unwrap();
    assert_eq!(doc.to_bru().unwrap(), source);
}

#[test]
fn never_panics_on_truncated_input() {
    for (_, source) in FIXTURES {
        for (end, _) in source.char_indices() {
            let _ = parse(&source[..end]);
            let _ = parse(&source[end..]);
        }
    }
}
