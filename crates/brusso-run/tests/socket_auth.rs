use brusso_bru::parse;
use brusso_run::draft;

#[test]
fn the_auth_of_a_socket_stays_beside_its_address() {
    for kind in ["ws", "grpc"] {
        let text = format!(
            "meta {{\n  name: a\n  type: {kind}\n}}\n\n{kind} {{\n  url: x\n  auth: none\n}}\n"
        );
        let mut doc = parse(&text).unwrap();
        draft::set_auth_mode(&mut doc, "bearer");
        assert_eq!(doc.auth_mode(), "bearer");
        let written = doc.to_bru().unwrap();
        assert!(!written.contains("get {"), "{written}");
        assert!(written.contains("auth: bearer"), "{written}");
    }
}
