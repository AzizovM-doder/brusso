use brusso_bru::{parse, Entry, MultipartField, PartValue};

const SOURCE: &str = "post {\n  url: http://a\n  body: multipartForm\n}\n\nbody:multipart-form {\n  title: My photo\n  meta: {\"a\":1} @contentType(application/json)\n  @description('two pictures')\n  photos: @file(img/a.png|/tmp/b.png) @contentType(image/png)\n  note: '''\n    line one\n    line two\n  ''' @contentType(text/plain)\n  ~off: @file()\n  empty: \n}\n";

fn text(value: &str) -> PartValue {
    PartValue::Text(value.into())
}

fn files(paths: &[&str]) -> PartValue {
    PartValue::Files(paths.iter().map(|p| p.to_string()).collect())
}

#[test]
fn reads_text_files_and_content_types_as_bruno_does() {
    let fields = parse(SOURCE).unwrap().multipart_fields();
    let got: Vec<_> = fields
        .iter()
        .map(|f| {
            (
                f.name.as_str(),
                f.value.clone(),
                f.content_type.as_deref(),
                f.enabled,
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("title", text("My photo"), None, true),
            ("meta", text("{\"a\":1}"), Some("application/json"), true),
            (
                "photos",
                files(&["img/a.png", "/tmp/b.png"]),
                Some("image/png"),
                true
            ),
            ("note", text("line one\nline two"), Some("text/plain"), true),
            ("off", files(&[]), None, false),
            ("empty", text(""), None, true),
        ]
    );
}

#[test]
fn an_unchanged_field_keeps_its_entry() {
    let doc = parse(SOURCE).unwrap();
    for entry in doc.entries("body:multipart-form") {
        let field = MultipartField::from(entry);
        assert_eq!(&field.to_entry(Some(entry)), entry);
    }
}

#[test]
fn a_written_field_reads_back_the_same() {
    for value in [
        text("plain"),
        text(""),
        text("a\nb"),
        files(&[]),
        files(&["a.png", "dir/b c.pdf"]),
    ] {
        for content_type in [None, Some("text/x-test; charset=utf-8".to_string())] {
            let field = MultipartField {
                name: "my field: 1".into(),
                value: value.clone(),
                content_type,
                enabled: false,
            };
            let mut doc = parse("body:multipart-form {\n  x: y\n}\n").unwrap();
            let entry: Entry = field.to_entry(None);
            if let brusso_bru::Item::Block(block) = &mut doc.nodes[0].item {
                block.content = brusso_bru::Content::Dict(vec![entry]);
            }
            let written = doc.to_bru().unwrap();
            let read = parse(&written).unwrap().multipart_fields();
            assert_eq!(read, [field], "{written}");
        }
    }
}
