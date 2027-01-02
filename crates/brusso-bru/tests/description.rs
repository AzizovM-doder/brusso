use brusso_bru::Entry;

#[test]
fn a_description_survives_being_written_and_read() {
    for text in [
        "plain",
        "it's quoted",
        "say \"hi\"",
        "two\nlines",
        "a '''block'''\nmore",
    ] {
        let mut entry = Entry::new("name", "value");
        entry.set_description(text);
        assert_eq!(entry.description(), text, "{:?}", entry.annotations);
    }
}

#[test]
fn clearing_a_description_keeps_other_annotations() {
    let mut entry = Entry::new("name", "value");
    entry.annotations.push("@other".to_string());
    entry.set_description("x");
    entry.set_description("");
    assert_eq!(entry.annotations, ["@other"]);
}
