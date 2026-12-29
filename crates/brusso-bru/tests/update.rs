//! Saving over an existing file must not lose anything.

use brusso_bru::{parse, Block, Content, Document, Entry, Item, Node, UpdateError, Value};

/// Layout and blocks Brusso does not model: odd indentation, blank lines
/// inside blocks, unknown names, a `{}` block and no canonical spacing.
const UNUSUAL: &str = "meta {
      name:    Unusual

  seq: 1
}
get {
  url: http://api.test/a
  body: none
}



some:future-block {
 indented once
      indented deeply
  }
  
}

headers {
  @description('who')
  x-a:    1
  ~x-b: 2
}

vars:post-response {}

tests {
  test(\"x\", () => {
    expect(1).to.equal(1);
  });
}

";

fn set_url(doc: &mut Document, url: &str) {
    for node in &mut doc.nodes {
        let Item::Block(Block { name, content }) = &mut node.item else {
            continue;
        };
        if let (true, Content::Dict(entries)) = (name == "get", content) {
            entries[0].value = Value::Text(url.to_string());
        }
    }
}

fn variants(source: &str) -> Vec<String> {
    let crlf = source.replace('\n', "\r\n");
    vec![
        source.to_string(),
        source.trim_end().to_string(),
        crlf.clone(),
        crlf.trim_end().to_string(),
        format!("\u{feff}{source}"),
        format!("\n\n{source}\n\n"),
    ]
}

#[test]
fn an_unedited_document_gives_back_the_same_bytes() {
    let fixtures = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures"))
        .unwrap()
        .map(|f| std::fs::read_to_string(f.unwrap().path()).unwrap());
    for source in fixtures.chain([UNUSUAL.to_string(), String::new()]) {
        for source in variants(&source) {
            let doc = parse(&source).unwrap();
            assert_eq!(doc.update(&source).unwrap(), source);
        }
    }
}

#[test]
fn an_edit_rewrites_only_its_own_block() {
    for source in variants(UNUSUAL) {
        let mut doc = parse(&source).unwrap();
        set_url(&mut doc, "http://api.test/b");
        let written = doc.update(&source).unwrap();

        let newline = if source.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let expected = source.replace(
            &format!("  url: http://api.test/a{newline}"),
            &format!("  url: http://api.test/b{newline}"),
        );
        assert_eq!(written, expected);
    }
}

#[test]
fn added_and_removed_blocks_leave_the_others_alone() {
    let mut doc = parse(UNUSUAL).unwrap();
    doc.nodes
        .retain(|n| !matches!(&n.item, Item::Block(b) if b.name == "headers"));
    doc.nodes.push(Node {
        blank_lines_before: 1,
        item: Item::Block(Block {
            name: "body:json".to_string(),
            content: Content::Text("{\n  \"a\": 1\n}".to_string()),
        }),
    });
    let written = doc.update(UNUSUAL).unwrap();

    let start = UNUSUAL.find("headers {").unwrap();
    let end = UNUSUAL.find("vars:post-response").unwrap();
    let mut expected = UNUSUAL.to_string();
    // The block goes with the blank line before it.
    expected.replace_range(start - 1..end - 1, "");
    let tail = expected.len() - 1;
    expected.insert_str(tail, "\nbody:json {\n  {\n    \"a\": 1\n  }\n}\n");
    assert_eq!(written, expected);
}

#[test]
fn a_block_added_after_a_missing_final_newline_starts_on_its_own_line() {
    let source = "get {\n  url: a\n}";
    let mut doc = parse(source).unwrap();
    doc.nodes.push(Node {
        blank_lines_before: 1,
        item: Item::Block(Block {
            name: "headers".to_string(),
            content: Content::Dict(vec![Entry::new("a", "1")]),
        }),
    });
    assert_eq!(
        doc.update(source).unwrap(),
        "get {\n  url: a\n}\n\nheaders {\n  a: 1\n}\n"
    );
}

#[test]
fn text_that_would_not_read_back_is_refused() {
    let source = "get {\n  url: a\n}\n\nheaders {\n  a: 1\n}\n";
    for (key, value) in [("~a", "1"), ("", "'''"), ("a\nb", "1"), ("a", "x\n'''\ny")] {
        let mut doc = parse(source).unwrap();
        let Item::Block(block) = &mut doc.nodes[1].item else {
            panic!("headers");
        };
        block.content = Content::Dict(vec![Entry::new(key, value)]);
        assert!(doc.update(source).is_err(), "{key:?}: {value:?}");
    }

    let mut doc = parse(source).unwrap();
    let Item::Block(block) = &mut doc.nodes[0].item else {
        panic!("get");
    };
    block.name = "two words".to_string();
    assert!(matches!(doc.update(source), Err(UpdateError::Mismatch(_))));
}

#[test]
fn spaces_around_a_typed_value_do_not_block_saving() {
    let source = "get {\n  url: a\n}\n";
    let mut doc = parse(source).unwrap();
    set_url(&mut doc, "http://api.test/b ");
    let written = doc.update(source).unwrap();
    assert_eq!(parse(&written).unwrap().url(), Some("http://api.test/b"));
}

#[test]
fn an_invalid_original_is_an_error() {
    let doc = Document::default();
    assert!(matches!(
        doc.update("get {\n"),
        Err(UpdateError::Original(_))
    ));
}
