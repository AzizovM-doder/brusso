//! Import from Postman, OpenAPI, Insomnia and WSDL; export to Postman and
//! OpenAPI.
//!
//! An import is read into an [`Imported`] tree first and then written out as a
//! new YAML collection, so a file that cannot be read leaves nothing behind.

mod insomnia;
mod openapi;
mod postman;
mod scripts;
mod wsdl;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use brusso_bru::{Document, KeyValue};
use serde_json::Value;

use crate::draft;
use crate::edit;
use crate::yml;

pub use openapi::export as export_openapi;
pub use postman::export as export_postman;

/// Larger files are not read.
const MAX_SIZE: u64 = 30 * 1024 * 1024;
/// Folders nested deeper than this are flattened into their parent.
const MAX_DEPTH: usize = 24;

/// A request, or a folder of them, read from another tool.
#[derive(Debug, Clone)]
pub enum Node {
    Folder {
        name: String,
        settings: Document,
        items: Vec<Node>,
    },
    Request {
        name: String,
        doc: Document,
    },
}

#[derive(Debug, Clone, Default)]
pub struct Environment {
    pub name: String,
    pub variables: Vec<KeyValue>,
    pub secrets: Vec<KeyValue>,
}

#[derive(Debug, Clone, Default)]
pub struct Collection {
    pub name: String,
    pub settings: Document,
    pub items: Vec<Node>,
    pub environments: Vec<Environment>,
    /// What could not be carried over, for the user to read.
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub enum Imported {
    Collection(Collection),
    /// An environment file, which goes into the open collection.
    Environment(Environment, Vec<String>),
}

/// Reads a Postman collection or environment, an OpenAPI 3 or Swagger 2
/// description, an Insomnia export or a WSDL file, and tells which it was.
pub fn read(path: &Path) -> Result<Imported, String> {
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("not a file".to_string());
    }
    if meta.len() > MAX_SIZE {
        return Err("the file is larger than 30 MB".to_string());
    }
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    parse(&text)
}

/// What a mock server answers according to an OpenAPI or Swagger file.
pub fn openapi_routes(path: &Path) -> Result<Vec<crate::mock::Route>, String> {
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > MAX_SIZE {
        return Err("not a file of at most 30 MB".to_string());
    }
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let value: Value = match serde_json::from_str(text) {
        Ok(value) => value,
        Err(_) => to_json(&serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?),
    };
    openapi::mock_routes(&value, path)
}

/// [`read`] for text already in memory.
pub fn parse(text: &str) -> Result<Imported, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if wsdl::recognizes(text) {
        return wsdl::import(text).map(Imported::Collection);
    }
    let value: Value = match serde_json::from_str(text) {
        Ok(value) => value,
        Err(json) => {
            let yaml: serde_yaml_ng::Value = serde_yaml_ng::from_str(text)
                .map_err(|e| format!("neither JSON ({json}) nor YAML ({e})"))?;
            to_json(&yaml)
        }
    };
    if insomnia::recognizes(&value) {
        insomnia::import(&value).map(Imported::Collection)
    } else if value.get("openapi").is_some() || value.get("swagger").is_some() {
        openapi::import(&value).map(Imported::Collection)
    } else if value.get("info").is_some() && value.get("item").is_some() {
        postman::import(&value).map(Imported::Collection)
    } else if value.get("values").is_some_and(Value::is_array) && value.get("name").is_some() {
        let (environment, warnings) = postman::environment(&value);
        Ok(Imported::Environment(environment, warnings))
    } else {
        Err("this is not a Postman, OpenAPI, Insomnia or WSDL file".to_string())
    }
}

/// YAML allows keys that are not text, such as the response codes of OpenAPI.
fn to_json(value: &serde_yaml_ng::Value) -> Value {
    use serde_yaml_ng::Value as Yaml;
    match value {
        Yaml::Null => Value::Null,
        Yaml::Bool(b) => Value::Bool(*b),
        Yaml::Number(n) => serde_json::from_str(&n.to_string()).unwrap_or(Value::Null),
        Yaml::String(s) => Value::String(s.clone()),
        Yaml::Sequence(items) => Value::Array(items.iter().map(to_json).collect()),
        Yaml::Mapping(map) => Value::Object(
            map.iter()
                .map(|(key, value)| {
                    let key = match key {
                        Yaml::String(s) => s.clone(),
                        other => text_of(&to_json(other)),
                    };
                    (key, to_json(value))
                })
                .collect(),
        ),
        Yaml::Tagged(tagged) => to_json(&tagged.value),
    }
}

/// A JSON value as the text of a field: strings as they are, `null` empty.
fn text_of(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn row(name: impl Into<String>, value: impl Into<String>, enabled: bool) -> KeyValue {
    KeyValue {
        name: name.into(),
        value: value.into(),
        enabled,
        description: String::new(),
    }
}

/// A new, empty request for an import to fill in.
fn blank_request(name: &str) -> Document {
    let text = yml::new_request(name, 1).expect("the template is valid");
    yml::read(&text).expect("the template is valid")
}

fn blank() -> Document {
    Document::default()
}

/// Sets the authentication of a request, or of folder or collection settings.
fn set_auth(doc: &mut Document, request: bool, mode: &str, fields: &[(&str, String)]) {
    if request {
        draft::set_auth_mode(doc, mode);
    } else {
        draft::set_field(doc, "auth", "mode", mode);
    }
    let block = format!("auth:{mode}");
    for (key, value) in fields {
        if !value.is_empty() {
            draft::set_field(doc, &block, key, value);
        }
    }
}

/// Siblings with the same name are told apart, as Bruno does: `name_1`.
fn labelled(name: &str, seen: &mut Vec<String>) -> String {
    let mut label = name.to_string();
    let mut number = 1;
    while seen.contains(&label) {
        label = format!("{name}_{number}");
        number += 1;
    }
    seen.push(label.clone());
    label
}

/// A file name no sibling has: `name`, `name_1`, `name_2`, …
fn unique(name: &str, taken: &mut Vec<String>) -> String {
    let base = edit::file_name(name).unwrap_or_else(|_| "untitled".to_string());
    let mut candidate = base.clone();
    let mut number = 1;
    while taken.contains(&candidate.to_lowercase())
        || matches!(
            candidate.to_lowercase().as_str(),
            "folder" | "collection" | "opencollection" | "environments" | "node_modules"
        )
    {
        candidate = format!("{base}_{number}");
        number += 1;
    }
    taken.push(candidate.to_lowercase());
    candidate
}

/// Writes `collection` into a new folder under `parent` and returns it.
pub fn write(parent: &Path, collection: &Collection) -> io::Result<PathBuf> {
    let mut name = edit::file_name(&collection.name).unwrap_or_else(|_| "Imported".to_string());
    let base = name.clone();
    for number in 2..100 {
        if !parent.join(&name).exists() {
            break;
        }
        name = format!("{base} {number}");
    }
    let root = edit::new_collection(parent, &name)?;
    let written = fill(&root, collection);
    if let Err(error) = written {
        // A half-made collection is worse than none.
        let _ = fs::remove_dir_all(&root);
        return Err(error);
    }
    Ok(root)
}

fn fill(root: &Path, collection: &Collection) -> io::Result<()> {
    let file = root.join("opencollection.yml");
    let text = fs::read_to_string(&file)?;
    let text = yml::write(&collection.settings, &text).map_err(io::Error::other)?;
    fs::write(&file, text)?;
    write_items(root, &collection.items, 0)?;
    for environment in &collection.environments {
        edit::save_environment(
            root,
            &environment.name,
            &environment.variables,
            &environment.secrets,
        )?;
    }
    Ok(())
}

fn write_items(folder: &Path, items: &[Node], depth: usize) -> io::Result<()> {
    let mut taken = Vec::new();
    let mut seen = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let seq = u32::try_from(index + 1).unwrap_or(u32::MAX);
        match item {
            Node::Folder {
                name,
                settings,
                items,
            } => {
                if depth >= MAX_DEPTH {
                    return Err(io::Error::other("the folders are nested too deeply"));
                }
                let name = &labelled(name, &mut seen);
                let path = folder.join(unique(name, &mut taken));
                fs::create_dir(&path)?;
                let template = yml::new_folder(name, Some(seq)).map_err(io::Error::other)?;
                let mut settings = settings.clone();
                draft::set_field(&mut settings, "meta", "name", name);
                draft::set_field(&mut settings, "meta", "seq", &seq.to_string());
                let text = yml::write(&settings, &template).map_err(io::Error::other)?;
                fs::write(path.join("folder.yml"), text)?;
                write_items(&path, items, depth + 1)?;
            }
            Node::Request { name, doc } => {
                let name = &labelled(name, &mut seen);
                let file = folder.join(format!("{}.yml", unique(name, &mut taken)));
                let template = yml::new_request(name, seq).map_err(io::Error::other)?;
                let mut doc = doc.clone();
                draft::set_field(&mut doc, "meta", "name", name);
                draft::set_field(&mut doc, "meta", "seq", &seq.to_string());
                let text = yml::write(&doc, &template)
                    .map_err(|e| io::Error::other(format!("{name}: {e}")))?;
                fs::write(file, text)?;
            }
        }
    }
    Ok(())
}
