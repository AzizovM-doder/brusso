//! Importing from and exporting to Postman and OpenAPI.

use std::path::{Path, PathBuf};

use brusso_run::collection::{read_document, Collection, Item};
use brusso_run::port::{self, Imported};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/port")
        .join(name)
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("brusso-port-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // Kept for comparing with Bruno's own converters.
        if std::env::var_os("BRUSSO_KEEP").is_none() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn import(name: &str, parent: &Folder) -> (PathBuf, Vec<String>) {
    let Imported::Collection(collection) = port::read(&fixture(name)).unwrap() else {
        panic!("not a collection");
    };
    let root = port::write(&parent.0, &collection).unwrap();
    (root, collection.warnings)
}

fn names(items: &[Item]) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        match item {
            Item::Folder(folder) => {
                out.push(format!("{}/", folder.name));
                out.extend(names(&folder.items));
            }
            Item::Request(request) => {
                assert_eq!(request.error, None);
                out.push(request.name.clone());
            }
        }
    }
    out
}

#[test]
fn postman_collection_is_imported() {
    let folder = Folder::new("postman");
    let (root, warnings) = import("shop.postman_collection.json", &folder);
    assert_eq!(warnings, ["saved response examples left out: 1"]);
    let collection = Collection::open(&root).unwrap();
    assert_eq!(collection.name, "Shop API");
    assert_eq!(
        names(&collection.items),
        [
            "Users/",
            "Get user",
            "Create user",
            "Create user_1",
            "Upload",
            "Search",
            "../evil"
        ]
    );
    // Nothing is written outside the collection, whatever a name says.
    assert!(root.join("-evil.yml").is_file());
    let read = |path: &str| read_document(&root.join(path)).unwrap();

    let get = read("Users/Get user.yml");
    assert_eq!(get.method().as_deref(), Some("GET"));
    assert_eq!(get.url(), Some("{{host}}/users/:id?full=1"));
    assert_eq!(get.query_params().len(), 2);
    assert!(!get.query_params()[1].enabled);
    assert_eq!(get.path_params()[0].value, "7");
    assert!(!get.headers()[1].enabled);
    assert_eq!(get.auth_mode(), "inherit");
    assert_eq!(
        get.tests(),
        "test(\"ok\", function () {\n  expect(res.getStatus()).to.equal(200);\n  \
         bru.setEnvVar(\"id\", res.getBody().id);\n});"
    );

    let create = read("Users/Create user.yml");
    assert_eq!(create.body_mode(), "json");
    assert_eq!(create.body("json"), Some("{\n  \"name\": \"{{name}}\"\n}"));
    assert_eq!(create.get("auth:basic", "password"), Some("p"));
    let update = read("Users/Create user_1.yml");
    assert_eq!(update.body_mode(), "formUrlEncoded");
    assert_eq!(update.auth_mode(), "none");
    assert!(!update.key_values("body:form-urlencoded")[1].enabled);

    let upload = read("Upload.yml");
    assert_eq!(upload.multipart_fields().len(), 2);
    assert_eq!(upload.get("auth:apikey", "placement"), Some("queryparams"));
    let search = read("Search.yml");
    assert_eq!(search.body_mode(), "graphql");
    assert_eq!(
        search.text_block("body:graphql"),
        Some("query { users { id } }")
    );
    let purge = read("-evil.yml");
    assert_eq!(purge.method().as_deref(), Some("PURGE"));
    assert_eq!(purge.headers()[1].value, "two: three");
    assert_eq!(purge.get("auth:oauth2", "grant_type"), Some("password"));
    assert!(!purge.settings().encode_url);
    assert_eq!(purge.settings().follow_redirects, Some(false));

    let settings = read("opencollection.yml");
    assert_eq!(settings.get("auth", "mode"), Some("bearer"));
    assert_eq!(settings.get("auth:bearer", "token"), Some("{{token}}"));
    assert_eq!(settings.request_vars()[0].name, "host");
    assert_eq!(settings.pre_request_script(), "bru.setVar('t', 1);");
    assert_eq!(settings.docs(), "The shop.");
}

#[test]
fn openapi_description_is_imported() {
    let folder = Folder::new("openapi");
    let (root, warnings) = import("pets.openapi.yaml", &folder);
    assert_eq!(warnings, ["1 cookie parameters were left out"]);
    let collection = Collection::open(&root).unwrap();
    assert_eq!(collection.name, "Pets");
    let mut listed = names(&collection.items);
    listed.sort();
    assert_eq!(
        listed,
        [
            "Add a pet",
            "Get a pet",
            "POST -login",
            "Send photo",
            "pets/",
            "removePet"
        ]
        .map(|n| n.replace("POST -login", "POST /login"))
    );
    assert_eq!(collection.environments[0].name, "Live");
    assert_eq!(
        collection.environments[0].environment.variables[0].value,
        "https://pets.test/v2"
    );
    let read = |path: &str| read_document(&root.join(path)).unwrap();
    let get = read("pets/Get a pet.yml");
    assert_eq!(get.url(), Some("{{baseUrl}}/pets/:petId"));
    assert_eq!(get.path_params()[0].value, "5");
    assert_eq!(get.query_params()[0].value, "true");
    assert!(!get.query_params()[0].enabled);
    assert_eq!(get.headers()[0].name, "X-Trace");
    assert_eq!(get.auth_mode(), "inherit");
    assert_eq!(read("pets/removePet.yml").auth_mode(), "none");
    let add = read("pets/Add a pet.yml");
    assert_eq!(add.auth_mode(), "apikey");
    assert_eq!(add.get("auth:apikey", "key"), Some("X-Api-Key"));
    // A schema that contains itself ends.
    assert!(add.body("json").unwrap().contains("\"Rex\""));
    let login = read("POST -login.yml");
    assert_eq!(login.key_values("body:form-urlencoded").len(), 2);
    let photo = read("Send photo.yml");
    assert_eq!(photo.body_mode(), "multipartForm");
    assert_eq!(photo.multipart_fields().len(), 2);
}

#[test]
fn a_collection_survives_export_and_import() {
    let folder = Folder::new("round");
    let (root, _) = import("shop.postman_collection.json", &folder);
    let exported = port::export_postman(&root).unwrap();
    let again = folder.0.join("again.json");
    std::fs::write(&again, &exported).unwrap();
    let Imported::Collection(collection) = port::read(&again).unwrap() else {
        panic!("not a collection");
    };
    let second = port::write(&folder.0, &collection).unwrap();
    assert!(second.ends_with("Shop API 2"));
    let a = Collection::open(&root).unwrap();
    let b = Collection::open(&second).unwrap();
    assert_eq!(names(&a.items), names(&b.items));
    for path in [
        "opencollection.yml",
        "Users/Get user.yml",
        "Users/Create user.yml",
        "Users/Create user_1.yml",
        "Upload.yml",
        "Search.yml",
        "-evil.yml",
    ] {
        let first = std::fs::read_to_string(root.join(path)).unwrap();
        let second = std::fs::read_to_string(second.join(path)).unwrap();
        if path != "opencollection.yml" {
            assert_eq!(first, second, "{path}");
        }
    }

    let openapi = port::export_openapi(&root, false).unwrap();
    let value: serde_json::Value = serde_json::from_str(&openapi).unwrap();
    assert_eq!(value["openapi"], "3.0.3");
    assert_eq!(value["paths"]["/users/{id}"]["get"]["summary"], "Get user");
    assert_eq!(
        value["paths"]["/users/{id}"]["get"]["security"][0]["bearerAuth"],
        serde_json::json!([])
    );
    assert_eq!(
        value["paths"]["/users"]["post"]["requestBody"]["content"]["application/json"]["schema"]
            ["properties"]["name"]["type"],
        "string"
    );
    // The description reads back.
    let file = folder.0.join("api.yaml");
    std::fs::write(&file, port::export_openapi(&root, true).unwrap()).unwrap();
    assert!(matches!(port::read(&file), Ok(Imported::Collection(_))));
}

#[test]
fn environments_and_other_files() {
    let Imported::Environment(environment, warnings) = port::parse(
        r#"{"name":"dev","values":[{"key":"a b","value":"1","enabled":true},
            {"key":"token","value":"s3cret","type":"secret"}],"_postman_variable_scope":"environment"}"#,
    )
    .unwrap() else {
        panic!("not an environment");
    };
    assert_eq!(environment.variables[0].name, "a_b");
    assert_eq!(environment.secrets[0].name, "token");
    assert_eq!(environment.secrets[0].value, "");
    assert_eq!(warnings.len(), 1);
    assert!(port::parse("{}").is_err());
    assert!(port::parse("not: [closed").is_err());
    assert!(port::parse(r#"{"info":{"schema":"https://x/v1.0.0"},"item":[]}"#).is_err());
}
