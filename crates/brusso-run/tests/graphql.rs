use brusso_run::graphql::{build, suggest, Operation, Picked, Schema};

fn schema() -> Schema {
    Schema::parse(include_str!("fixtures/introspection.json")).unwrap()
}

fn picked(paths: &[&str]) -> Picked {
    paths
        .iter()
        .map(|p| p.split('/').map(str::to_string).collect())
        .collect()
}

/// Set BRUSSO_KEEP to a folder to check the queries with another reader.
fn keep(name: &str, query: &str, variables: &str) {
    if let Ok(folder) = std::env::var("BRUSSO_KEEP") {
        let folder = std::path::PathBuf::from(folder);
        std::fs::write(folder.join(format!("{name}.graphql")), query).unwrap();
        std::fs::write(folder.join(format!("{name}.json")), variables).unwrap();
    }
}

#[test]
fn reads_the_schema() {
    let schema = schema();
    assert_eq!(schema.root(Operation::Query), Some("Query"));
    assert_eq!(schema.root(Operation::Mutation), Some("Mutation"));
    assert_eq!(schema.root(Operation::Subscription), None);
    let users = schema.fields("Query").iter().find(|f| f.name == "users");
    let users = users.unwrap();
    assert_eq!(users.ty.written, "[User!]!");
    assert!(users.ty.list && users.ty.required);
    assert!(!users.args[0].needed());
    assert!(schema.has_fields("Hit") && !schema.has_fields("Role"));
    assert_eq!(schema.possible("Hit"), ["User", "Post"]);
    assert_eq!(
        Schema::parse(r#"{"errors":[{"message":"introspection is off"}]}"#).unwrap_err(),
        "introspection is off"
    );
}

#[test]
fn builds_a_query_with_variables() {
    let (query, variables) = build(
        &schema(),
        Operation::Query,
        &picked(&[
            "user/name",
            "user/posts/title",
            "user/posts/(first)",
            "user/friend",
            "users/id",
            "version",
        ]),
    );
    assert_eq!(
        query,
        "query($id: ID!, $first: Int) {
  user(id: $id) {
    name
    posts(first: $first) {
      title
    }
    friend {
      __typename
    }
  }
  users {
    id
  }
  version
}"
    );
    // Compared as values: the order of the keys depends on serde_json's features.
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&variables).unwrap(),
        serde_json::json!({ "id": "", "first": 0 })
    );
    keep("query", &query, &variables);
}

#[test]
fn builds_unions_mutations_and_repeated_argument_names() {
    let (query, variables) = build(
        &schema(),
        Operation::Query,
        &picked(&[
            "search/...User/name",
            "search/...Post/comments/(limit)",
            "user",
        ]),
    );
    assert!(
        query.starts_with("query($id: ID!, $text: String!, $limit: Int) {"),
        "{query}"
    );
    assert!(
        query.contains("... on User {\n      name\n    }"),
        "{query}"
    );
    assert!(query.contains("comments(limit: $limit)"), "{query}");
    keep("union", &query, &variables);

    let (query, variables) = build(
        &schema(),
        Operation::Mutation,
        &picked(&["createUser/id", "createUser/friend/friend/id"]),
    );
    assert!(
        query.starts_with("mutation($input: UserInput!) {"),
        "{query}"
    );
    let values: serde_json::Value = serde_json::from_str(&variables).unwrap();
    assert_eq!(
        values,
        serde_json::json!({"input": {"name": "", "role": "ADMIN"}})
    );
    keep("mutation", &query, &variables);

    let twice = picked(&["user/id", "user/friend/posts/comments/(limit)"]);
    let (query, _) = build(&schema(), Operation::Query, &twice);
    assert!(query.contains("$limit: Int"), "{query}");

    assert_eq!(
        build(&schema(), Operation::Query, &Picked::new()),
        (String::new(), String::new())
    );
    assert_eq!(
        build(&schema(), Operation::Subscription, &picked(&["x"])).0,
        ""
    );
}

/// The suggestions where `|` stands.
fn suggested(schema: &Schema, marked: &str) -> Vec<String> {
    let offset = marked.find('|').unwrap();
    let source = marked.replacen('|', "", 1);
    let (_, found) = suggest(schema, &source, offset);
    found.into_iter().map(|s| s.text).collect()
}

#[test]
fn suggests_what_fits_at_the_cursor() {
    let schema = schema();
    let at = |marked: &str| suggested(&schema, marked);
    assert_eq!(at("qu|"), ["query"]);
    assert_eq!(at("query { ver|"), ["version"]);
    assert_eq!(
        at("{ user(id: \"{\") { na| } }"),
        ["name", "oldName", "__typename"]
    );
    // An alias does not change which field's type is entered.
    assert_eq!(at("{ me: user(id: 1) { posts { ti| } } }"), ["title"]);
    assert_eq!(
        at("{ user(id: 1) { friend { na| } posts } ver }")[0],
        "name"
    );
    assert_eq!(at("{ user(id: 1) { id } ver| }"), ["version"]);
    assert_eq!(at("{ user(id: 1) { posts(fi|) } }"), ["first"]);
    assert_eq!(at("{ user(id: 1) { posts(first: 2, |) } }"), ["tag"]);
    assert_eq!(at("{ users(role: ADM|) { id } }"), ["ADMIN"]);
    assert_eq!(at("query Q($r: Role, $n: Int) { users(role: $|) }"), ["$r"]);
    assert_eq!(at("mutation { createUser(notify: |) }"), ["true", "false"]);
    assert_eq!(at("mutation { createUser(input: { ro|"), ["role"]);
    assert_eq!(
        at("mutation { createUser(input: {name: \"a\", role: M|"),
        ["MEMBER", "ADMIN"]
    );
    assert_eq!(at("query ($u: Us|"), ["UserInput"]);
    assert_eq!(at("{ search(text: \"a\") { ... on Po|"), ["Post"]);
    assert_eq!(at("{ search(text: \"a\") { ... on Post { ti|"), ["title"]);
    assert_eq!(at("fragment F on User { ro| }"), ["role"]);
    assert_eq!(
        at("{ user(id: 1) { ...F| } } fragment Fields on User { id }"),
        ["Fields"]
    );
    assert_eq!(at("{ version @|"), ["@include", "@skip"]);
    assert_eq!(at("{ version @skip(i|"), ["if"]);
    // Nothing inside a string or a comment.
    assert!(at("{ search(text: \"ve|").is_empty());
    assert!(at("{ # ve|").is_empty());
}
