use brusso_run::collection::{Collection, Item};
use brusso_run::port::{self, Imported};

fn names(items: &[Item]) -> String {
    items
        .iter()
        .map(|item| match item {
            Item::Folder(f) => format!("{}[{}]", f.name, names(&f.items)),
            Item::Request(r) => r.name.clone(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Imports `text` and reads back what was written.
fn written(tag: &str, text: &str) -> (Collection, Vec<String>) {
    let Imported::Collection(imported) = port::parse(text).unwrap() else {
        panic!("not a collection");
    };
    let parent = std::env::temp_dir().join(format!("brusso-more-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&parent);
    std::fs::create_dir_all(&parent).unwrap();
    let root = port::write(&parent, &imported).unwrap();
    let collection = Collection::open(&root).unwrap();
    (collection, imported.warnings)
}

fn file(items: &[Item], name: &str) -> String {
    for item in items {
        match item {
            Item::Folder(f) => {
                let found = file(&f.items, name);
                if !found.is_empty() {
                    return found;
                }
            }
            Item::Request(r) if r.name == name => {
                return std::fs::read_to_string(&r.path).unwrap();
            }
            Item::Request(_) => {}
        }
    }
    String::new()
}

const INSOMNIA4: &str = r#"{"_type":"export","__export_format":4,"resources":[
 {"_id":"wrk","_type":"workspace","name":"Shop"},
 {"_id":"fld","_type":"request_group","parentId":"wrk","name":"Users"},
 {"_id":"r1","_type":"request","parentId":"fld","name":"List","method":"GET",
  "url":"{{ _.base }}/users","parameters":[{"name":"q","value":"1"}],
  "authentication":{"type":"bearer","token":"{{ _.token }}"}},
 {"_id":"r2","_type":"request","parentId":"wrk","name":"Add","method":"POST",
  "url":"{{ base }}/users","body":{"mimeType":"application/json","text":"{\"a\":1}"}},
 {"_id":"e1","_type":"environment","parentId":"wrk","name":"Base","data":{"base":"http://x","db":{"port":5}}},
 {"_id":"e2","_type":"environment","parentId":"e1","name":"Prod","data":{"base":"https://y"}}
]}"#;

#[test]
fn imports_insomnia_4() {
    let (collection, _) = written("insomnia4", INSOMNIA4);
    assert_eq!(collection.name, "Shop");
    assert_eq!(names(&collection.items), "Users[List] Add");
    let list = file(&collection.items, "List");
    assert!(list.contains("{{base}}/users"), "{list}");
    assert!(list.contains("{{token}}"), "{list}");
    assert!(file(&collection.items, "Add").contains("\"a\":1"));
    let prod = collection
        .environments
        .iter()
        .find(|e| e.name == "Prod")
        .unwrap();
    let values: Vec<_> = prod
        .environment
        .variables
        .iter()
        .map(|v| (v.name.as_str(), v.value.as_str()))
        .collect();
    assert_eq!(values, [("base", "https://y"), ("db.port", "5")]);
}

#[test]
fn imports_insomnia_5_yaml() {
    let text = "type: collection.insomnia.rest/5.0\nname: Five\ncollection:\n  - name: Group\n    \
                children:\n      - name: Ping\n        method: GET\n        url: http://x/ping\n\
                environments:\n  name: Base\n  data:\n    a: b\n";
    let (collection, _) = written("insomnia5", text);
    assert_eq!(names(&collection.items), "Group[Ping]");
    assert_eq!(collection.environments[0].name, "Base");
}

const WSDL: &str = r#"<?xml version="1.0"?>
<definitions name="Calc" targetNamespace="http://calc.test/"
  xmlns="http://schemas.xmlsoap.org/wsdl/" xmlns:soap="http://schemas.xmlsoap.org/wsdl/soap/"
  xmlns:tns="http://calc.test/" xmlns:s="http://www.w3.org/2001/XMLSchema">
 <types><s:schema targetNamespace="http://calc.test/">
  <s:element name="Add"><s:complexType><s:sequence>
    <s:element name="a" type="s:int"/><s:element name="note" type="tns:Note"/>
  </s:sequence></s:complexType></s:element>
  <s:complexType name="Note"><s:sequence><s:element name="text" type="s:string"/></s:sequence></s:complexType>
 </s:schema></types>
 <message name="AddIn"><part name="p" element="tns:Add"/></message>
 <portType name="CalcPort"><operation name="Add"><input message="tns:AddIn"/></operation></portType>
 <binding name="CalcBinding" type="tns:CalcPort"><soap:binding transport="http://schemas.xmlsoap.org/soap/http"/>
  <operation name="Add"><soap:operation soapAction="http://calc.test/Add"/></operation></binding>
 <service name="Calculator"><port name="CalcSoap" binding="tns:CalcBinding">
  <soap:address location="http://calc.test/service"/></port></service>
</definitions>"#;

#[test]
fn imports_wsdl() {
    let (collection, warnings) = written("wsdl", WSDL);
    assert!(warnings.is_empty());
    assert_eq!(collection.name, "Calculator");
    assert_eq!(names(&collection.items), "CalcSoap[Add]");
    let add = file(&collection.items, "Add");
    for expected in [
        "http://calc.test/service",
        "SOAPAction",
        "<web:Add>",
        "<web:a>0</web:a>",
        "<web:text>?</web:text>",
    ] {
        assert!(add.contains(expected), "{expected} not in {add}");
    }
    // A document type, which could expand entities, is refused.
    let hostile = WSDL.replace(
        "<definitions",
        "<!DOCTYPE d [<!ENTITY x \"y\">]><definitions",
    );
    assert!(port::parse(&hostile).is_err());
}

#[test]
fn mocks_the_responses_of_an_openapi_file() {
    let file = std::env::temp_dir().join(format!("brusso-mock-{}.yaml", std::process::id()));
    std::fs::write(
        &file,
        "openapi: 3.0.0\nservers:\n  - url: https://x.test/v1\npaths:\n  /users/{id}:\n    get:\n      \
         summary: One user\n      responses:\n        '200':\n          description: ok\n          \
         content:\n            application/json:\n              schema:\n                type: object\n                \
         properties:\n                  id: {type: integer}\n        '404':\n          \
         description: missing\n        default:\n          description: other\n",
    )
    .unwrap();
    let routes = port::openapi_routes(&file).unwrap();
    assert_eq!(routes.len(), 2);
    assert_eq!(routes[0].method, "GET");
    assert_eq!(routes[0].path, "/v1/users/:id");
    assert_eq!(routes[0].example.status, 200);
    assert!(routes[0].example.body.contains("\"id\": 0"));
    assert_eq!(routes[1].example.status, 404);
    assert!(routes[1].example.body.is_empty());
    std::fs::remove_file(file).unwrap();
}
